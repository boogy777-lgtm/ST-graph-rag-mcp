# Полный Rust-бэкенд

Дата: 7 декабря 2026 года. Ветка миграции: `migration/rust-complete`. Этот отчёт относится к полной реализации после R1; исторический [отчёт R1](RUST-R1-IMPLEMENTATION.md) сохраняет свой исходный объём проверки.

## Реализация

| Область | Реализация | Основная проверка |
|---|---|---|
| Чистое извлечение ST | `stgraph-core`: source snapshots, UTF-16 позиции, comment masks, entities, calls и publication planning | 78 извлечений из Bun, Unicode/BOM/CRLF fixtures |
| Хранилище | `stgraph-app::store`: typed queries, один SQLite owner, bounded admission, per-file transaction, durable references и relink | Реальная SQLite, migrations, rollback/cancel/close, graph contracts |
| Индексирование | `indexing`, `lsp`, `workspace`: pinned Trust, owned child/requests, scan/hash/no-op, rename/delete, batch/reset | Real Trust и отказоустойчивый fake child; cold restart, alias/Windows paths |
| MCP | 21 исполняемый tool, два статических ресурса и три resource template; codecs и presentation отделены от application | 80 записанных protocol exchanges, target-contract fixtures и реальное индексирование |
| HTTP и dashboard | Native Axum, embedded React assets, graph/analytics/actions, WebSocket telemetry v2 | Настоящие HTTP/WS клиенты, UI unit и native browser suite |
| Экспорт | Askama, consistent DB/source snapshots, ownership manifest, staging/intent/recovery, safe names | Markdown/YAML golden, ручные изменения, repair, collisions, subprocess crash checkpoints |
| Поставка | Один Rust app executable и отдельный pinned `trust-lsp`, ZIP для Windows/Linux | Native imports, извлечённый архив, пустой PATH без Bun/Node, CLI/MCP/HTTP/WS |

Rust не вызывает Bun, TypeScript или Node для выполнения пользовательских операций. Bun остаётся build/test инструментом React UI и отдельного immutable эталона в differential CI.

## Проверки и границы доказательства

Полный внешний harness: `scripts/verify-rust-product.py`. Он сравнивает сохранённый Bun wire corpus с Rust по структуре внешнего JSON и отдельно разобранного `content[].text`. Порядок массивов, ID, отсутствие поля и `null` сохраняются. Именованные изменения применяются точечно; неизвестные расхождения остаются ошибками.

`scripts/compare-rust-backend.py` запускает Bun и Rust по очереди с одним Trust binary. Сравниваются все semantic rows девяти таблиц после полной индексации, одной правки и удаления. Нормализация ограничена временным workspace, database timestamps и parsing metadata JSON. Порядок SQL rows без ORDER BY не является wire-контрактом. Холодный no-op обязан сохранить факты и обработать ноль файлов. Измеряются не менее трёх пар, startup — отдельной серией из 20 запусков каждого executable. Эти небольшие корпуса не являются benchmark промышленного проекта.

`scripts/verify-rust-upgrade.py` создаёт БД настоящим Bun, закрывает всех владельцев, выполняет SQLite backup, открывает прежнюю БД Rust и проверяет query/no-op/change/delete/export. Затем восстанавливает backup и исходники, запускает прежний Bun и сравнивает запросы и полный восстановленный снимок. Старая программа не используется как fallback Rust.

Статус всей широкой матрицы определяется отчётами конкретного revision и OS, а не числом зарегистрированных tools. На revision `41997ef` полный Linux CI прошёл: 622 проверки продукта, 18 браузерных тестов и 583 проверки извлечённого архива; отдельно подтверждён запуск sibling Trust. [CI run](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47839177899). Ранее локальная загрузка Chromium была заблокирована HTTP 403; это ограничение локального окружения не относится к прошедшему CI. Полный Windows run остаётся отдельным обязательным gate до переключения.

## Контракт и известные границы анализа

Редакция API — `rust-v1`; [target contract](RUST-R1-TARGET-CONTRACT.md) содержит все D-* изменения. ID и extraction version 1 сохранены. FSM показывает реальные candidates и честно сообщает, что извлечение states/transitions ещё не реализовано. Структурный data flow не обещает вычисление всех значений программы. При изменении signature/type/build LSP не заявляется полная semantic invalidation всех callers; удаление/rename, durable references и адресный relink проверяются отдельно.

Индексирование сохраняет имеющиеся extraction semantics, включая их границы. Изменение qualified identity, более богатые поля/variable lists и полноценный CASE extractor требуют отдельного изменения модели и fixtures. Успешная миграция runtime не является заявлением о новом уровне ST-анализа.

Для source действует лимит 4 MiB на файл с явной ошибкой. Telemetry и очереди ограничены, UI сообщает о gaps/reset. Экспорт принимает владение только по manifest/intent; старый vault без подтверждённого ownership автоматически не перезаписывается. Подробности и процедура перехода — в [cutover guide](RUST-CUTOVER.md).

## Размер и производительность

Чистая Linux release-сборка приложения занимает 11 900 776 байт (11,35 MiB) против 110 561 456 байт (105,44 MiB) Bun baseline. В повторном парном замере startup median — 3,930 против 133,479 мс, application RSS после полной индексации — 12,043 против 61,035 MiB. Это один трёхфайловый корпус на общей машине; отдельный Trust учитывается отдельно.

Ускорение не универсально: graph median вырос на 0,107 мс, incremental export median/p95 — на 0,343/0,333 мс. Сохранены исходный прогон с большими хвостами задержек, повторный прогон на тех же executable hashes и [разбор регрессий](evidence/rust-complete/performance-review.md). Никакие гарантии публикации или полнота графа ради измерений не убирались.

## Экономия метаданных для code mode

| Измерение `o200k_base` | Токены |
|---|---:|
| Исходный каталог Bun | 2 037 |
| Каталог Rust, включая 18 явных `directory` | 1 810 |
| Общие MCP instructions, JSON string | 46 |
| Rust всего | **1 856** |

Сокращение — **181 токен, 8,89%**. Schema и runtime validation сохраняют нужную информацию, общие директивы передаются один раз. Это измерение метаданных одним tokenizer; оно не доказывает расход Claude tokenizer, число вызовов или точность конкретной модели. Исторический компактный proposal сохранён отдельно; активный контракт задаёт `mcp/catalog.json`.

## Воспроизведение

```bash
python scripts/build-rust.py --release
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python scripts/verify-rust-product.py bin/st-graph-rag-mcp --trust-lsp bin/trust-lsp --evidence artifacts/product.json
python scripts/package-rust.py --output dist-release
```

На Windows executable имеет суффикс `.exe`; команды тестирования и упаковки одинаковы. Real-Trust Rust tests запускаются дополнительно с `STGRAPH_REAL_TRUST_LSP` и `--ignored`. Полный CI также собирает отдельный Bun baseline из commit `f01737183274778a2845e57c3a7043597e8eb6c4`, выполняет paired/upgrade проверки и сохраняет сырые отчёты вместе с hashes приложения, Trust, lockfiles и embedded assets.
