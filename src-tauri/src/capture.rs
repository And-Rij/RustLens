use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tauri_plugin_log::log;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageEncoder, RgbaImage};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, async_runtime::spawn_blocking};
use xcap::Monitor;

use crate::{
    geometry::{Rect, selection_rect},
    overlay, result_window,
};

pub(crate) const MAIN_LABEL: &str = "main";
const FRAME_CLOSED: &str = "Кадр уже закрито. Почніть виділення знову.";
const CAPTURE_FAILED: &str =
    "Не вдалося захопити екран. Спробуйте віконний або borderless режим гри.";
const BLANK_FRAME: &str =
    "Кадр порожній. Схоже, гра в ексклюзивному повноекранному режимі — перемкніть її у віконний.";

fn capture_failed(error: impl std::fmt::Display) -> String {
    log::error!("Screen capture failed: {error}");
    CAPTURE_FAILED.into()
}

#[derive(Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub origin: (i32, i32),
    pub image: RgbaImage,
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FramePreview {
    pub width: u32,
    pub height: u32,
    pub image_url: String,
}

#[derive(Debug, Serialize, specta::Type)]
pub struct FragmentPreview {
    pub id: u32,
    pub preview: FramePreview,
}

#[derive(Debug, Clone)]
struct Fragment {
    id: u32,
    image: Arc<DynamicImage>,
    screen_rect: Rect,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum CapturePhase {
    #[default]
    Idle,
    Active,
    Finishing,
}

#[derive(Debug, Default)]
struct CaptureSession {
    id: u64,
    phase: CapturePhase,
}

#[derive(Debug, Default)]
pub struct CaptureState {
    frame: Mutex<Option<Frame>>,
    fragment: Mutex<Option<Fragment>>,
    session: Mutex<CaptureSession>,
    main_was_hidden: AtomicBool,
    result_was_visible: AtomicBool,
    /// The last selected screen area, captured again by the repeat shortcut.
    pinned_area: Mutex<Option<Rect>>,
}

impl CaptureState {
    pub(crate) fn set_pinned_area(&self, area: Option<Rect>) {
        if let Ok(mut pinned) = self.pinned_area.lock() {
            *pinned = area;
        }
    }

    fn pinned_area(&self) -> Option<Rect> {
        self.pinned_area.lock().ok().and_then(|pinned| *pinned)
    }

    fn set_main_was_hidden(&self, hidden: bool) {
        self.main_was_hidden.store(hidden, Ordering::SeqCst);
    }

    fn main_was_hidden(&self) -> bool {
        self.main_was_hidden.load(Ordering::SeqCst)
    }

    fn try_begin(&self) -> Option<u64> {
        let mut session = self.session.lock().ok()?;
        if session.phase != CapturePhase::Idle {
            return None;
        }

        session.id = session.id.wrapping_add(1);
        session.phase = CapturePhase::Active;
        self.set_main_was_hidden(false);
        self.result_was_visible.store(false, Ordering::SeqCst);
        Some(session.id)
    }

    fn active_session(&self) -> Option<u64> {
        let session = self.session.lock().ok()?;
        (session.phase == CapturePhase::Active).then_some(session.id)
    }

    fn try_finish(&self, id: u64) -> bool {
        let Ok(mut session) = self.session.lock() else {
            return false;
        };
        if session.phase != CapturePhase::Active || session.id != id {
            return false;
        }

        // Keep the next capture out while the current overlay is being closed.
        session.phase = CapturePhase::Finishing;
        true
    }

    fn end(&self) {
        if let Ok(mut session) = self.session.lock() {
            session.phase = CapturePhase::Idle;
        }
    }

    fn store_frame(&self, frame: Frame) -> Result<(), String> {
        *self
            .frame
            .lock()
            .map_err(|_| "Стан захоплення недоступний.".to_string())? = Some(frame);

        Ok(())
    }

    fn clear_frame(&self) {
        if let Ok(mut frame) = self.frame.lock() {
            *frame = None;
        }
    }

    fn frame_preview(&self) -> Result<FramePreview, String> {
        let frame = self
            .frame
            .lock()
            .map_err(|_| "Стан захоплення недоступний.".to_string())?;

        let frame = frame.as_ref().ok_or(FRAME_CLOSED)?;

        preview_of(frame.width, frame.height, frame.image.as_raw())
    }

    fn crop_selection(
        &self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<(RgbaImage, Rect), String> {
        let frame = self
            .frame
            .lock()
            .map_err(|_| "Стан захоплення недоступний.".to_string())?;

        let frame = frame.as_ref().ok_or(FRAME_CLOSED)?;

        let rect = selection_rect(frame.width, frame.height, x, y, width, height)?;

        let image = image::imageops::crop_imm(
            &frame.image,
            rect.x as u32,
            rect.y as u32,
            rect.width as u32,
            rect.height as u32,
        )
        .to_image();

        let screen_rect = Rect::new(
            i64::from(frame.origin.0) + rect.x,
            i64::from(frame.origin.1) + rect.y,
            rect.width,
            rect.height,
        );

        Ok((image, screen_rect))
    }

    fn store_fragment(&self, image: RgbaImage, screen_rect: Rect) -> Result<(), String> {
        let mut latest = self
            .fragment
            .lock()
            .map_err(|_| "Стан захоплення недоступний.".to_string())?;
        let id = latest.as_ref().map_or(1, |item| item.id.wrapping_add(1));
        *latest = Some(Fragment {
            id,
            image: Arc::new(DynamicImage::ImageRgba8(image)),
            screen_rect,
        });

        Ok(())
    }

    fn latest_fragment(&self) -> Result<Option<Fragment>, String> {
        self.fragment
            .lock()
            .map(|fragment| fragment.clone())
            .map_err(|_| "Стан захоплення недоступний.".to_string())
    }

    pub(crate) fn fragment_rect(&self) -> Result<Option<Rect>, String> {
        Ok(self.latest_fragment()?.map(|fragment| fragment.screen_rect))
    }

    pub(crate) fn fragment_image(&self, id: u32) -> Result<Arc<DynamicImage>, String> {
        self.latest_fragment()?
            .filter(|fragment| fragment.id == id)
            .map(|fragment| fragment.image)
            .ok_or_else(|| "Фрагмент оновлено. Виділіть область ще раз.".to_string())
    }

    fn fragment_preview(&self) -> Result<Option<FragmentPreview>, String> {
        let Some(fragment) = self.latest_fragment()? else {
            return Ok(None);
        };

        let preview = preview_of(
            fragment.screen_rect.width as u32,
            fragment.screen_rect.height as u32,
            fragment.image.as_bytes(),
        )?;
        Ok(Some(FragmentPreview {
            id: fragment.id,
            preview,
        }))
    }
}

fn preview_of(width: u32, height: u32, rgba: &[u8]) -> Result<FramePreview, String> {
    let mut png = Vec::new();

    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|error| {
            log::error!("PNG preview encoding failed: {error}");
            "Не вдалося підготувати зображення.".to_string()
        })?;

    Ok(FramePreview {
        width,
        height,
        image_url: format!("data:image/png;base64,{}", STANDARD.encode(png)),
    })
}

// Async + spawn_blocking: sync commands run on the main thread, and PNG-encoding a full
// monitor frame there would freeze every window.
#[tauri::command]
#[specta::specta]
pub async fn get_capture_frame(window: WebviewWindow) -> Result<FramePreview, String> {
    if window.label() != overlay::LABEL {
        return Err("Кадр доступний лише у вікні виділення.".into());
    }

    let app = window.app_handle().clone();
    encode_off_main_thread(move || app.state::<CaptureState>().frame_preview()).await
}

async fn encode_off_main_thread<T: Send + 'static>(
    encode: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    spawn_blocking(encode).await.map_err(|error| {
        log::error!("Preview worker failed: {error}");
        "Не вдалося підготувати зображення.".to_string()
    })?
}

#[tauri::command]
#[specta::specta]
pub fn show_overlay(app: AppHandle) -> Result<(), String> {
    overlay::show(&app)
}

#[tauri::command]
#[specta::specta]
// Tauri creates WebView2 windows off the IPC event thread to avoid a deadlock.
pub async fn submit_selection(
    window: WebviewWindow,
    state: tauri::State<'_, CaptureState>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    if window.label() != overlay::LABEL {
        return Err("Виділення приймається лише з вікна виділення.".into());
    }

    let session_id = state.active_session().ok_or(FRAME_CLOSED)?;
    let (image, screen_rect) = state.crop_selection(x, y, width, height)?;
    if !state.try_finish(session_id) {
        return Err(FRAME_CLOSED.into());
    }

    let app = window.app_handle();
    if let Err(error) = state.store_fragment(image, screen_rect) {
        discard_capture(app, &state);
        return Err(error);
    }

    state.clear_frame();
    overlay::close(app);
    pin_area(app, &state, screen_rect);
    present_fragment(app, &state, screen_rect);
    state.end();

    Ok(())
}

/// Every selection becomes the pinned area; it is saved so it survives a restart.
fn pin_area(app: &AppHandle, state: &CaptureState, area: Rect) {
    state.set_pinned_area(Some(area));
    let app = app.clone();
    // A failed save only costs the area after a restart; the selection itself already worked.
    spawn_blocking(move || {
        if let Err(error) = crate::settings::save_pinned_area(&app, area) {
            log::error!("Failed to save the pinned area: {error}");
        }
    });
}

/// Shows the stored fragment next to its place on screen, or in the main window as a fallback.
fn present_fragment(app: &AppHandle, state: &CaptureState, screen_rect: Rect) {
    let main = app.get_webview_window(MAIN_LABEL);
    if let Some(main) = &main
        && state.main_was_hidden()
        && main.is_visible().is_ok_and(|visible| !visible)
    {
        // Keep the main window available from the taskbar while reading over the game.
        let _ = main.minimize();
        let _ = main.show();
    }

    if let Err(error) = result_window::open(app, screen_rect) {
        log::error!("Failed to open the result window: {error}");
        if let Some(main) = main {
            let _ = main.show();
            let _ = main.unminimize();
            let _ = main.set_focus();
            let _ = app.emit_to(MAIN_LABEL, "fragment-ready", ());
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn get_fragment(app: AppHandle) -> Result<Option<FragmentPreview>, String> {
    encode_off_main_thread(move || app.state::<CaptureState>().fragment_preview()).await
}

#[tauri::command]
#[specta::specta]
pub fn cancel_capture(app: AppHandle) -> Result<(), String> {
    let state = app.state::<CaptureState>();
    if let Some(session_id) = state.active_session()
        && state.try_finish(session_id)
    {
        discard_capture(&app, &state);
    }

    Ok(())
}

pub(crate) async fn begin_capture(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<CaptureState>();

    let Some(session_id) = state.try_begin() else {
        return Ok(());
    };

    let result = capture_into_state(app, &state).await;

    if result.is_ok() {
        watch_overlay_readiness(app, session_id);
    } else if state.try_finish(session_id) {
        discard_capture(app, &state);
    }

    result
}

/// Captures the pinned area again and shows it like a fresh selection. Without an area, or once
/// it is off every monitor, the selection overlay opens instead and its area becomes pinned.
pub(crate) async fn repeat_capture(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<CaptureState>();
    let Some(area) = state.pinned_area() else {
        return begin_capture(app).await;
    };
    let Some(session_id) = state.try_begin() else {
        return Ok(());
    };

    let captured = capture_area(app, &state, area).await;
    // No overlay and no readiness timer here, so nothing else can finish this session.
    state.try_finish(session_id);
    match captured {
        Ok(Some((image, screen_rect))) => {
            if let Err(error) = state.store_fragment(image, screen_rect) {
                discard_capture(app, &state);
                return Err(error);
            }
            present_fragment(app, &state, screen_rect);
            state.end();
            Ok(())
        }
        Ok(None) => {
            discard_capture(app, &state);
            begin_capture(app).await
        }
        Err(error) => {
            discard_capture(app, &state);
            Err(error)
        }
    }
}

/// The area's pixels and their screen bounds; `None` when no monitor shows the area any more.
async fn capture_area(
    app: &AppHandle,
    state: &CaptureState,
    area: Rect,
) -> Result<Option<(RgbaImage, Rect)>, String> {
    let center = (
        (area.x + area.width / 2) as i32,
        (area.y + area.height / 2) as i32,
    );
    // A failed lookup means the monitor layout changed since the area was selected.
    let Ok(monitor) = monitor_rect_at(center) else {
        return Ok(None);
    };
    let Some(area) = area
        .intersection(monitor)
        .filter(|area| area.width >= 4 && area.height >= 4)
    else {
        return Ok(None);
    };

    let mut faded = hide_main_over(app, state, area)?;
    // Unlike a selection, a result window beside the area may stay: only one over it would be captured.
    if let Some(result) = app.get_webview_window(result_window::LABEL)
        && result.is_visible().map_err(capture_failed)?
        && window_rect(&result)?.intersects(area)
    {
        result.hide().map_err(capture_failed)?;
        state.result_was_visible.store(true, Ordering::SeqCst);
        faded = true;
    }
    if faded {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    let frame = spawn_blocking(move || capture_monitor_at(center))
        .await
        .map_err(capture_failed)??;
    if is_blank(&frame) {
        return Err(BLANK_FRAME.into());
    }

    let origin = (i64::from(frame.origin.0), i64::from(frame.origin.1));
    let local = Rect::new(
        area.x - origin.0,
        area.y - origin.1,
        area.width,
        area.height,
    )
    .intersection(Rect::new(0, 0, frame.width.into(), frame.height.into()))
    .ok_or_else(|| capture_failed("the pinned area is outside the captured frame"))?;
    let image = image::imageops::crop_imm(
        &frame.image,
        local.x as u32,
        local.y as u32,
        local.width as u32,
        local.height as u32,
    )
    .to_image();

    Ok(Some((
        image,
        Rect::new(
            local.x + origin.0,
            local.y + origin.1,
            local.width,
            local.height,
        ),
    )))
}

/// Hides the main window if it would appear in `region` of the frame; returns whether it did.
fn hide_main_over(app: &AppHandle, state: &CaptureState, region: Rect) -> Result<bool, String> {
    let main = app
        .get_webview_window(MAIN_LABEL)
        .ok_or("Головне вікно недоступне.")?;
    let visible = main.is_visible().map_err(capture_failed)?
        && !main.is_minimized().map_err(capture_failed)?;
    if !(visible && window_rect(&main)?.intersects(region)) {
        return Ok(false);
    }

    main.hide().map_err(capture_failed)?;
    // Only a window we hid comes back: refocusing one left on another monitor takes focus from the game.
    state.set_main_was_hidden(true);
    Ok(true)
}

async fn capture_into_state(app: &AppHandle, state: &CaptureState) -> Result<(), String> {
    let cursor = app.cursor_position().map_err(capture_failed)?;
    let point = (cursor.x as i32, cursor.y as i32);

    let monitor = monitor_rect_at(point)?;
    let needs_hide = hide_main_over(app, state, monitor)?;

    let mut result_overlaps_monitor = false;
    if let Some(result) = app.get_webview_window(result_window::LABEL)
        && result.is_visible().map_err(capture_failed)?
    {
        result_overlaps_monitor = window_rect(&result)?.intersects(monitor);
        result.hide().map_err(capture_failed)?;
        state.result_was_visible.store(true, Ordering::SeqCst);
    }

    if needs_hide || result_overlaps_monitor {
        // The compositor keeps fading the window out after hide() returns.
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    let frame = spawn_blocking(move || capture_monitor_at(point))
        .await
        .map_err(capture_failed)??;

    if is_blank(&frame) {
        return Err(BLANK_FRAME.into());
    }

    let (origin, width, height) = (frame.origin, frame.width, frame.height);

    state.store_frame(frame)?;

    overlay::create(app, origin, width, height)
}

/// If the overlay never reports readiness, restore the app instead of trapping it hidden.
fn watch_overlay_readiness(app: &AppHandle, session_id: u64) {
    let app = app.clone();

    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(3)).await;

        if overlay::is_visible(&app) {
            return;
        }

        let state = app.state::<CaptureState>();
        if state.try_finish(session_id) {
            discard_capture(&app, &state);
        }
    });
}

fn discard_capture(app: &AppHandle, state: &CaptureState) {
    overlay::close(app);
    state.clear_frame();
    restore_main(app);
    if state.result_was_visible.load(Ordering::SeqCst)
        && let Some(result) = app.get_webview_window(result_window::LABEL)
    {
        let _ = result.show();
        let _ = result.set_focus();
    }
    state.end();
}

/// Brings the main window back only if the capture hid it.
fn restore_main(app: &AppHandle) {
    let state = app.state::<CaptureState>();

    if !state.main_was_hidden() {
        return;
    }

    if let Some(main) = app.get_webview_window(MAIN_LABEL) {
        let _ = main.show();
        let _ = main.set_focus();
    }
}

fn monitor_rect_at(point: (i32, i32)) -> Result<Rect, String> {
    let monitor = Monitor::from_point(point.0, point.1).map_err(capture_failed)?;

    Ok(Rect::new(
        monitor.x().map_err(capture_failed)? as i64,
        monitor.y().map_err(capture_failed)? as i64,
        monitor.width().map_err(capture_failed)? as i64,
        monitor.height().map_err(capture_failed)? as i64,
    ))
}

fn window_rect(window: &WebviewWindow) -> Result<Rect, String> {
    let position = window.outer_position().map_err(capture_failed)?;
    let size = window.outer_size().map_err(capture_failed)?;

    Ok(Rect::new(
        position.x as i64,
        position.y as i64,
        size.width as i64,
        size.height as i64,
    ))
}

pub fn capture_monitor_at(point: (i32, i32)) -> Result<Frame, String> {
    let monitor = Monitor::from_point(point.0, point.1).map_err(capture_failed)?;

    let origin = (
        monitor.x().map_err(capture_failed)?,
        monitor.y().map_err(capture_failed)?,
    );

    let image = monitor.capture_image().map_err(capture_failed)?;

    let (width, height) = image.dimensions();

    Ok(Frame {
        width,
        height,
        origin,
        image,
    })
}

/// Game frames are never uniform; one colour means the capture returned nothing.
pub fn is_blank(frame: &Frame) -> bool {
    let mut pixels = frame.image.pixels();

    let Some(first) = pixels.next() else {
        return true;
    };

    frame.image.pixels().step_by(50).all(|pixel| pixel == first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_timeout_cannot_finish_a_new_capture() {
        let state = CaptureState::default();
        let first = state.try_begin().unwrap();
        assert!(state.try_finish(first));
        assert!(state.try_begin().is_none());
        state.end();

        let second = state.try_begin().unwrap();
        assert!(!state.try_finish(first));
        assert!(state.try_finish(second));
    }

    #[test]
    fn replaced_fragment_id_cannot_open_the_new_image() {
        let state = CaptureState::default();
        state
            .store_fragment(RgbaImage::new(4, 4), Rect::new(0, 0, 4, 4))
            .unwrap();
        let first = state.fragment_preview().unwrap().unwrap();
        state
            .store_fragment(RgbaImage::new(8, 8), Rect::new(0, 0, 8, 8))
            .unwrap();
        let latest = state.fragment_preview().unwrap().unwrap();

        assert!(state.fragment_image(first.id).is_err());
        assert_eq!(state.fragment_image(latest.id).unwrap().width(), 8);
    }

    #[test]
    fn cropped_fragment_keeps_its_bounds_on_a_secondary_monitor() {
        let state = CaptureState::default();
        state
            .store_frame(Frame {
                width: 100,
                height: 100,
                origin: (-100, 200),
                image: RgbaImage::new(100, 100),
            })
            .unwrap();

        let (image, screen_rect) = state.crop_selection(0.1, 0.2, 0.3, 0.4).unwrap();
        state.store_fragment(image, screen_rect).unwrap();
        state.clear_frame();

        let fragment = state.latest_fragment().unwrap().unwrap();
        assert_eq!(fragment.screen_rect, Rect::new(-93, 217, 36, 46));
        let preview = state.fragment_preview().unwrap().unwrap().preview;
        assert_eq!((preview.width, preview.height), (36, 46));
    }
}
