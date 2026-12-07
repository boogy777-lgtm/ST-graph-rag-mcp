# Linux evidence: первый срез R1

Дата: 7 декабря 2026 года. Проверенная implementation revision: `5b63f154c6cbc8d6a74f8dabdd33ebd5ae06ad46`. Исходное дерево было чистым во время записи build profile. Этот отдельный commit добавляет отчёты к уже проверенной реализации.

| Проверка | Результат |
|---|---|
| `cargo test --workspace --locked` | 61 passed, 0 failed |
| Внешний replay release executable | 131 passed, 0 failed |
| `cargo fmt --all -- --check` | passed |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | passed |
| `bun run typecheck`, `bun run lint` | passed |
| Baseline capture script, отдельная TypeScript проверка | passed |
| Python scripts, `py_compile` | passed |

## Release artifact

- Target: `x86_64-unknown-linux-gnu`.
- Toolchain: `rustc 1.100.1 (20ddd0171 2026-11-25)`.
- Размер: **7,055,080 bytes / 6.728 MiB**.
- SHA-256: `ea703a025558dd9f90c88674933846cac8695cbdc93005abd634eeac24d83b83`.
- Реальные Vite assets включены в executable; их размеры и hashes — в build profile и contract replay.
- Runtime launch проверен с PATH без Bun/Node и отсутствующим Trust; реализованные queries/reset используют SQLite напрямую.
- `ldd` показывает Linux libc/libm/libgcc_s и loader; отдельного libsqlite в динамических imports нет. Это не проверка Windows CRT/DLL.

Это размер среза с четырьмя tools и одним resource. Сравнение с полным Bun backend не является измерением выигрыша полной миграции.

## Единичные наблюдения процесса

- Spawn → публикация порта: 20.886 ms.
- Initialize round trip: 0.443 ms.
- VmRSS после initialize: 5,349,376 bytes.

Это один запуск после сборки, без управления OS page cache и без парного baseline benchmark. Историческое имя поля `coldPortPublicationMs` в JSON означает свежий процесс; оно не доказывает холодный filesystem cache. Из этих значений нельзя выводить p50/p95, скорость индексации или память полного продукта.

## Файлы

- [build-profile.json](build-profile.json): revision, чистота source tree, toolchain, lock hash, asset hashes, target-filtered Cargo resolver inventory с лицензиями/features. Inventory включает dev/build dependencies и не утверждает, что все packages попали в executable; license/security audit ещё требуется.
- [contract-replay.json](contract-replay.json): все внешние проверки с явной проекцией реализованного интерфейса и baseline provenance.
- [sqlite-profile.json](sqlite-profile.json): реальная bundled SQLite version/source ID/compile options и pragmas.
- [features.txt](features.txt): `cargo tree --locked -e features --target x86_64-unknown-linux-gnu`.
- [native-dependencies.txt](native-dependencies.txt): фактический `ldd` release artifact.
- [rust-tests.txt](rust-tests.txt): полный вывод Rust tests для implementation revision.

Windows результаты публикуются отдельным workflow. Этот каталог не закрывает весь R1; открытые gates перечислены в [RUST-R1-IMPLEMENTATION.md](../../../RUST-R1-IMPLEMENTATION.md).
