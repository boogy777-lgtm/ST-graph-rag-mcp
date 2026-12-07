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

Статус широкой матрицы определяется отчётами конкретного revision и OS. На объединённом head `352c9ed` [CI 47851577622](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47851577622) полностью прошёл на Linux: 177 Rust tests и два отдельно выполненных real-Trust теста, 35 UI unit tests, 18 browser cases, 628 проверок продукта, 28 upgrade/rollback проверок, девять paired semantic comparisons и 589 проверок распакованного архива. Подтверждены sibling Trust, освобождение handles и отказ verifier при поздней ошибке cleanup.

Windows того же дерева прошёл 180 Rust tests, один платформенный real-Trust тест, UI, 628 проверок продукта и 28 upgrade/rollback проверок. Затем paired benchmark обнаружил непустой список дочерних PID после cold no-op. Старый отчёт не сохранил runtime/pair/image/creation time и не позволяет установить причину; следующие Windows gates были пропущены после ошибки. Новый diagnostic harness сохраняет этот контекст и partial failure evidence, сохраняя строгую проверку. Полный Windows run остаётся обязательным до переключения. [Точные manifests, raw reports и исходный failure](evidence/rust-complete/ci-47851577622/README.md).

Дополнен внешний сценарий `reset_graph(force=true) → index` на неизменённых исходниках: он проверяет очистку всех девяти таблиц, повторное индексирование без skip, восстановление semantic rows и закрытие нового Trust child. Узкий локальный запуск прошёл 96 проверок на уже собранном Linux executable `36ad853`; следующие product/archive CI runs выполняют этот сценарий на своей точной сборке. Старые reports не получают его покрытие задним числом.

## Контракт и известные границы анализа

Редакция API — `rust-v1`; [target contract](RUST-R1-TARGET-CONTRACT.md) содержит все D-* изменения. ID и extraction version 1 сохранены. FSM показывает реальные candidates и честно сообщает, что извлечение states/transitions ещё не реализовано. Структурный data flow не обещает вычисление всех значений программы. При изменении signature/type/build LSP не заявляется полная semantic invalidation всех callers; удаление/rename, durable references и адресный relink проверяются отдельно.

Индексирование сохраняет имеющиеся extraction semantics, включая их границы. Изменение qualified identity, более богатые поля/variable lists и полноценный CASE extractor требуют отдельного изменения модели и fixtures. Успешная миграция runtime не является заявлением о новом уровне ST-анализа.

Для source действует лимит 4 MiB на файл с явной ошибкой. Telemetry и очереди ограничены, UI сообщает о gaps/reset. Экспорт принимает владение только по manifest/intent; старый vault без подтверждённого ownership автоматически не перезаписывается. Подробности и процедура перехода — в [cutover guide](RUST-CUTOVER.md).

## Размер и производительность

Linux artifact CI 47851577622 занимает **11 890 808 байт** (11,34 MiB) против 110 561 456 байт (105,44 MiB) Bun baseline. Startup median — **2,239 против 65,616 мс**, application RSS после полной индексации — **13,777 против 69,551 MiB**. Отдельный Trust занимает 6 257 176 байт и измеряется отдельно от приложения. Это один трёхфайловый корпус на CI runner, не промышленный benchmark.

Экспорт медленнее: first-export median **3,988 против 2,151 мс**, incremental median/p95 — **2,054/2,284 против 0,559/0,745 мс**. Сохраняются staged publication, ownership/source checks и recovery. Предыдущий CI показал ещё большие задержки; его raw samples не исключены из [разбора регрессий](evidence/rust-complete/performance-review.md). Новый запуск не доказывает исчезновение прежних хвостов. Windows timing report этого checkpoint отсутствует из-за описанного выше failure, поэтому Linux результаты на Windows не переносятся.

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
