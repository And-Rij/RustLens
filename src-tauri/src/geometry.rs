// Serialized for the pinned area kept in settings.json.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Rect {
    pub(crate) x: i64,
    pub(crate) y: i64,
    pub(crate) width: i64,
    pub(crate) height: i64,
}

impl Rect {
    pub(crate) fn new(x: i64, y: i64, width: i64, height: i64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn right(&self) -> i64 {
        self.x + self.width
    }

    fn bottom(&self) -> i64 {
        self.y + self.height
    }

    /// The overlapping part, or `None` when the rectangles share no area.
    pub(crate) fn intersection(&self, other: Rect) -> Option<Rect> {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        (right > left && bottom > top).then(|| Rect::new(left, top, right - left, bottom - top))
    }

    pub(crate) fn intersects(&self, other: Rect) -> bool {
        // A rectangle without area cannot overlap anything.
        self.width > 0
            && self.height > 0
            && other.width > 0
            && other.height > 0
            && self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

pub(crate) fn selection_rect(
    frame_width: u32,
    frame_height: u32,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<Rect, String> {
    if ![x, y, width, height].iter().all(|value| value.is_finite()) {
        return Err("Некоректні координати виділення.".into());
    }

    let frame_width_f = f64::from(frame_width);
    let frame_height_f = f64::from(frame_height);

    let left_f = x * frame_width_f;
    let right_f = (x + width) * frame_width_f;
    let top_f = y * frame_height_f;
    let bottom_f = (y + height) * frame_height_f;

    let left_f = left_f.clamp(0.0, frame_width_f);
    let right_f = right_f.clamp(0.0, frame_width_f);
    let top_f = top_f.clamp(0.0, frame_height_f);
    let bottom_f = bottom_f.clamp(0.0, frame_height_f);

    // 0.1 + 0.3 is 0.4000000000000001 in f64; without snapping that becomes an extra pixel.
    const EDGE_EPSILON: f64 = 1e-6;

    let left = (left_f + EDGE_EPSILON).floor() as i64;
    let top = (top_f + EDGE_EPSILON).floor() as i64;
    let right = (right_f - EDGE_EPSILON).ceil() as i64;
    let bottom = (bottom_f - EDGE_EPSILON).ceil() as i64;

    if right - left < 4 || bottom - top < 4 {
        return Err("Виділіть більшу область.".into());
    }

    let left = (left - 3).max(0);
    let top = (top - 3).max(0);
    let right = (right + 3).min(frame_width as i64);
    let bottom = (bottom + 3).min(frame_height as i64);

    Ok(Rect::new(left, top, right - left, bottom - top))
}

pub(crate) fn result_window_rect(
    selection: Rect,
    work_area: Rect,
    window_size: (u32, u32),
    gap: u32,
) -> Option<Rect> {
    let width = i64::from(window_size.0).min(work_area.width);
    let height = i64::from(window_size.1).min(work_area.height);
    if width <= 0 || height <= 0 {
        return None;
    }

    let max_x = work_area.right() - width;
    let max_y = work_area.bottom() - height;
    let aligned_x = selection.x.clamp(work_area.x, max_x);
    let aligned_y = selection.y.clamp(work_area.y, max_y);
    let gap = i64::from(gap);
    let candidates = [
        (aligned_x, selection.bottom() + gap),
        (aligned_x, selection.y - gap - height),
        (selection.right() + gap, aligned_y),
        (selection.x - gap - width, aligned_y),
    ];

    candidates
        .into_iter()
        .map(|(x, y)| {
            let placed = Rect::new(
                x.clamp(work_area.x, max_x),
                y.clamp(work_area.y, max_y),
                width,
                height,
            );
            let overlap_width =
                (placed.right().min(selection.right()) - placed.x.max(selection.x)).max(0) as u64;
            let overlap_height =
                (placed.bottom().min(selection.bottom()) - placed.y.max(selection.y)).max(0) as u64;
            let overlap = overlap_width * overlap_height;
            let shift = placed.x.abs_diff(x) + placed.y.abs_diff(y);
            (placed, (overlap, shift))
        })
        .min_by_key(|&(_, score)| score)
        .map(|(placed, _)| placed)
}

#[cfg(test)]
mod tests {
    use super::{Rect, result_window_rect, selection_rect};

    fn rect(x: i64, y: i64, width: i64, height: i64) -> Rect {
        Rect::new(x, y, width, height)
    }

    #[test]
    fn identical_rects_intersect() {
        assert!(rect(10, 10, 100, 50).intersects(rect(10, 10, 100, 50)));
    }

    #[test]
    fn partial_overlap_intersects_both_ways() {
        let left = rect(0, 0, 100, 100);
        let right = rect(50, 50, 100, 100);

        assert!(left.intersects(right));
        assert!(right.intersects(left));
    }

    #[test]
    fn containment_intersects() {
        let monitor = rect(0, 0, 1920, 1080);
        let window = rect(-100, 100, 400, 300);

        assert!(monitor.intersects(window));
        assert!(window.intersects(monitor));
    }

    #[test]
    fn separated_rects_do_not_intersect() {
        assert!(!rect(0, 0, 100, 100).intersects(rect(200, 0, 100, 100)));
        assert!(!rect(0, 200, 100, 100).intersects(rect(0, 0, 100, 100)));
    }

    #[test]
    fn touching_edges_do_not_intersect() {
        // Pixel rectangles are half-open: right edge is the first pixel outside.
        assert!(!rect(0, 0, 100, 100).intersects(rect(100, 0, 100, 100)));
        assert!(!rect(0, 0, 100, 100).intersects(rect(0, 100, 100, 100)));
    }

    #[test]
    fn touching_corners_do_not_intersect() {
        assert!(!rect(0, 0, 100, 100).intersects(rect(100, 100, 100, 100)));
    }

    #[test]
    fn negative_origins_work() {
        // A monitor left of the primary one starts at negative x.
        let monitor = rect(-1920, 0, 1920, 1080);

        assert!(monitor.intersects(rect(-500, 200, 400, 300)));
        assert!(!monitor.intersects(rect(0, 0, 100, 100)));
    }

    #[test]
    fn intersection_clips_to_the_shared_part() {
        let monitor = rect(-1920, 0, 1920, 1080);
        assert_eq!(
            rect(-100, 1000, 300, 200).intersection(monitor),
            Some(rect(-100, 1000, 100, 80))
        );
        assert_eq!(rect(0, 0, 10, 10).intersection(monitor), None);
        assert_eq!(
            rect(-10, 0, 10, 10).intersection(monitor),
            Some(rect(-10, 0, 10, 10))
        );
    }

    #[test]
    fn zero_sized_rects_never_intersect() {
        let monitor = rect(0, 0, 1920, 1080);

        assert!(!rect(50, 50, 0, 0).intersects(monitor));
        assert!(!rect(50, 50, 0, 100).intersects(monitor));
        assert!(!rect(50, 50, 100, 0).intersects(monitor));
        assert!(!monitor.intersects(rect(50, 50, 0, 0)));
    }

    #[test]
    fn selection_in_the_middle_adds_padding() {
        let selected = selection_rect(1000, 1000, 0.1, 0.2, 0.3, 0.4).unwrap();

        // 100..400 x 200..600, then 3 px outward on every side.
        assert_eq!(selected, rect(97, 197, 306, 406));
    }

    #[test]
    fn selection_rounds_outward_on_fractional_pixels() {
        let selected = selection_rect(1000, 1000, 0.1, 0.1, 0.2005, 0.2).unwrap();

        // Right edge is 300.5 px: it must be included, so ceil -> 301, not floor -> 300.
        assert_eq!(selected, rect(97, 97, 207, 206));
    }

    #[test]
    fn selection_is_clamped_to_the_frame() {
        let selected = selection_rect(1920, 1080, 0.95, 0.95, 0.2, 0.2).unwrap();

        assert_eq!(selected, rect(1821, 1023, 99, 57));
    }

    #[test]
    fn selection_never_leaves_negative_coordinates() {
        let selected = selection_rect(1000, 1000, -0.1, -0.1, 0.2, 0.2).unwrap();

        assert_eq!(selected, rect(0, 0, 103, 103));
    }

    #[test]
    fn tiny_selection_is_rejected() {
        assert!(selection_rect(1000, 1000, 0.1, 0.1, 0.003, 0.3).is_err());
        assert!(selection_rect(1000, 1000, 0.1, 0.1, 0.3, 0.003).is_err());
    }

    #[test]
    fn empty_selection_is_rejected() {
        assert!(selection_rect(1000, 1000, 0.1, 0.1, 0.0, 0.0).is_err());
    }

    #[test]
    fn non_finite_coordinates_are_rejected() {
        assert!(selection_rect(1000, 1000, f64::NAN, 0.1, 0.2, 0.2).is_err());
        assert!(selection_rect(1000, 1000, 0.1, 0.1, f64::INFINITY, 0.2).is_err());
    }

    #[test]
    fn padding_stops_at_the_frame_edge() {
        let selected = selection_rect(100, 100, 0.0, 0.0, 0.05, 0.05).unwrap();

        assert_eq!(selected, rect(0, 0, 8, 8));
    }

    #[test]
    fn dragging_right_to_left_is_normalised_by_the_caller() {
        // Fractions always describe left/top plus size; negative width is invalid input.
        assert!(selection_rect(1000, 1000, 0.5, 0.5, -0.3, 0.2).is_err());
    }

    #[test]
    fn result_window_stays_in_the_work_area_and_avoids_covering_the_selection() {
        let work_area = rect(-1200, 30, 1200, 770);
        let cases = [
            (rect(-1100, 80, 400, 80), rect(-1100, 172, 320, 200)),
            (rect(-220, 730, 180, 45), rect(-320, 518, 320, 200)),
            (rect(-950, 150, 600, 520), rect(-338, 150, 320, 200)),
            (rect(-1150, 100, 1030, 630), rect(-320, 100, 320, 200)),
        ];

        for (selection, expected) in cases {
            assert_eq!(
                result_window_rect(selection, work_area, (320, 200), 12),
                Some(expected),
                "selection {selection:?}"
            );
        }
    }

    #[test]
    fn result_window_shrinks_to_a_small_work_area() {
        let work_area = rect(100, 30, 300, 180);
        assert_eq!(
            result_window_rect(rect(110, 40, 30, 30), work_area, (320, 200), 12),
            Some(work_area)
        );
    }

    #[test]
    fn result_window_requires_a_nonempty_work_area() {
        assert_eq!(
            result_window_rect(rect(110, 40, 30, 30), rect(100, 30, 300, 0), (320, 200), 12),
            None
        );
    }
}
