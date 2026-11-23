# Tauri + React + Typescript

This template should help get you started developing with Tauri, React and Typescript in Vite.

## Локальний запуск із OCR

Для Rust-збірки потрібен LLVM з `libclang`. Якщо Cargo не знаходить бібліотеку, вкажіть каталог із нею через `LIBCLANG_PATH`.

```sh
pnpm install
pnpm models:download
pnpm tauri dev
```

`pnpm models:download` готує ресурси PP-OCRv6 small і перевіряє їхні SHA-256 перед запуском або збіркою. Розпізнавання виконується локально на CPU.

Для перекладу запустіть [Llama App](https://llama.app/) і завантажте модель. RustLens показує моделі з локального API `http://127.0.0.1:9931/v1`. У компактному вікні перший переклад запускається автоматично, коли вибрана модель завантажена в пам’ять. Якщо модель ще не вибрано, RustLens підставляє єдину завантажену в пам’ять модель, якщо така є. Після виправлення розпізнаного тексту натисніть «Перекласти».

## Перевірка вікна результату на Windows

1. У віконному або borderless режимі натисніть `Ctrl+Shift+L` і обведіть рядок. Перевірте, що вікно з розпізнаним текстом з’явилося поруч і вмістилося в межах монітора.
2. Виділіть інший рядок, поки вікно результату відкрите. Попереднє вікно має зникнути з кадру, а результат має оновитися.
3. Натисніть `Esc` і перевірте, що вікно сховалося й керування повернулося до гри.

## Збірка інсталятора Windows

```sh
pnpm models:download
pnpm tauri build --bundles nsis -- --locked
```

Інсталятор з’явиться в `src-tauri/target/release/bundle/nsis/`. Файли PP-OCRv6 входять до пакета, тож на комп’ютері користувача OCR готовий до локального запуску після встановлення.

## Перевірка на Ubuntu і macOS

Workflow [Desktop checks](.github/workflows/desktop-checks.yml) збирає RustLens, запускає тести Rust і окремо перевіряє завантаження OCR-моделей. Його можна запустити в GitHub Actions після додавання репозиторію на GitHub. Захоплення, гарячі клавіші та переклад у грі перевіряються окремо в настільному сеансі.

## Recommended IDE Setup

- [VS Code](https://code.visualstudio.com/) + [Tauri](https://marketplace.visualstudio.com/items?itemName=tauri-apps.tauri-vscode) + [rust-analyzer](https://marketplace.visualstudio.com/items?itemName=rust-lang.rust-analyzer)
