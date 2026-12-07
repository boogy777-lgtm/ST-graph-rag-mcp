# Продолжение миграции после R1

Дата: 7 декабря 2026 года. R1 уже включён в `main`; native backend продолжен до полного продуктового интерфейса. Этот документ фиксирует дополнительные исправления и проверку candidate после [полной реализации](RUST-COMPLETE-IMPLEMENTATION.md). Он дополняет [матрицу](RUST-PARITY-MATRIX.md), [target contract](RUST-R1-TARGET-CONTRACT.md) и [порядок перехода](RUST-CUTOVER.md).

## Реализованный переход

Приложение выполняет все 21 MCP tools, два статических ресурса и три resource template через Rust application services. В том же executable находятся CLI, HTTP, WebSocket и embedded dashboard. Индексирование использует отдельный управляемый процесс Trust из закреплённого submodule; SQLite и экспорт принадлежат native приложению. Backend source под `src/` удалён, кроме самостоятельного `src/ui/`; runtime dependencies Bun/Zod/MCP TypeScript SDK больше не нужны поставке.

Bun остаётся инструментом сборки и проверки React UI. Сравнение со старым backend выполняется отдельным executable из неизменяемой исторической revision, в собственной копии workspace. Старый runtime не является fallback нового приложения.

## Исправления при завершении

| Механизм | Изменение и проверка |
|---|---|
| Entity/calls resources | Typed projection исполняет составные SELECT в одном read transaction одного SQLite owner. Между SELECT тест выполняет внешний WAL commit и проверяет согласованность результата. |
| Dashboard analytics | SQL aggregates возвращают нужные метрики и hotspots без materialization полного графа; SQLite authorizer запрещает чтение посторонних таблиц в regression test. |
| Batch control | `status`/`abort` проверяют directory и владельца сессии. Чужой workspace не получает сессию; отсутствующий путь не создаётся; control call не меняет active workspace. |
| WebSocket shutdown | Lifetime регистрируется до передачи upgrade в Axum; admission закрывается, все sockets/ещё не завершённые upgrades отменяются и ожидаются. Нормальный close: 1001/server_shutdown; backpressure: 1013/telemetry_backpressure. |
| LSP diagnostics | Поддержаны negotiated pull diagnostics вместе с push notifications; fake child и настоящий pinned Trust проверяют обновления после изменения source. |
| Analyzer discovery | Тесты приоритета конфигурации и isolated package launch с пустым PATH подтверждают D-LSP-DEFAULT. Явный неработающий путь не заменяется найденным sibling. |
| Graph queries | Индексы adjacency используются при обходе; CPU work проверяет cancellation. Cost regression проверяет план и вычислительный бюджет на циклах/DAG. |
| UI refresh | Snapshot generation передаётся в graph store; устаревший HTTP response не заменяет новый граф. |
| Baseline compatibility | Сохранены абсолютные строки `removedFiles`, порядок ошибок codec, фактическое представление enum members. Incremental export пропускает неизменённые entity pages, но переписывает index, как исходный backend. |
| Verification ownership | External harness закрывает все запущенные процессы, включая ошибки/timeout, и проверяет освобождение БД/бинарников после распаковки архива. |

## Доказательства

Локальный полный Cargo-набор: **178 passed, 0 failed, 2 ignored**. Оба ignored real-Trust теста отдельно выполнены успешно: edit/rename/delete/UTF-16, холодный no-op без LSP и symlink workspace. UI unit: **35 passed, 116 assertions**; typecheck и Biome пройдены. Эти результаты относятся к исходному candidate; итоговые artifact/CI gates ниже сохраняют отдельную привязку.

Источник каждой проверки — код, фактический исполняемый файл и соответствующий отчёт. Предыдущие сохранённые результаты находятся в [evidence](evidence/rust-complete/); они сохраняют свои исходные hashes и не приписываются новой сборке.

Полный набор включает Rust contracts, real Trust, replay immutable wire/codec corpus, реальный index/batch/export, CLI/HTTP/WS, malformed framing, shutdown, extracted package без Bun/Node, paired semantic snapshots и upgrade/rollback. UI имеет unit/type/lint и native Playwright проверки. Итоговый workflow собирает независимый Bun baseline, запускает проверки на Windows и Linux и сохраняет provenance обоих executable и UI.

Локальный browser launch в этой среде завершился до UI assertions: `/usr/bin/chromium` указывает на отсутствующий executable. Это не успешный browser gate. Результат native browser на поддерживаемой платформе определяется CI с установленным Chromium.

PR7 включён в полную ветку миграции коммитом `352c9ed`. [CI №59](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47849225306) успешно проверил точный commit `aa9d7b1` на Ubuntu и Windows: по 628 продуктовых проверок, 28 проверок перехода/отката, 9 парных сравнений, 18 браузерных сценариев и 589 проверок распакованного архива. Отдельные hashes, исходные отчёты и наблюдавшееся замедление экспорта сохранены в [continuation evidence](evidence/rust-complete/continuation/README.md). CI №61 прошёл на Ubuntu, но Windows получил ошибку доступа во время старта одного shutdown-сценария. В отчёте сохранён этот отказ и исправление наблюдателя discovery-файла, а также дополнительная диагностика старта и тест восстановления предыдущего port file. Итоговый head проверяется отдельным CI; успешный старый артефакт не переименовывается в новый. Широкая строка parity matrix не получает `verified` только по наличию обработчика, количеству тестов или уменьшению бинарника.

Отдельный [CI 47851577622](evidence/rust-complete/ci-47851577622/README.md) проверял объединённый checkpoint `352c9ed`: Linux прошёл полностью; Windows прошёл product и upgrade/rollback, затем остановился на cold-child assertion парного benchmark. Из общей ветки сохранены новые проверки очистки графа с повторной индексацией неизменённых файлов и диагностика процесса при отказе benchmark. Точные исходные revisions, hashes и ограничения приведены в [индексе доказательств](evidence/rust-complete/README.md).

## Границы

Schema v5, extraction version 1 и baseline identities сохранены. FSM показывает candidates с явным ограничением states/transitions; data flow остаётся структурной проекцией CALLS. Миграция не добавляет полноценную semantic invalidation всех callers при произвольной смене языка/Trust. No-op избегает LSP и записи фактов, но всё равно сканирует и хеширует source.

Небольшой paired corpus проверяет совпадение всех semantic rows девяти таблиц, warm/cold no-op и несколько timing series. Он не подтверждает производительность большого промышленного проекта. Экспорт соблюдает ownership и проверяет source revision; существующий vault без подтверждённого manifest не перезаписывается автоматически. Выпуск и переключение рабочей установки выполняются после platform gates по [cutover guide](RUST-CUTOVER.md).
