# R1: первый работающий Rust-срез

Дата: 7 декабря 2026 года. **R1 выполняется. Это разработческая сборка, а не полная замена production backend.** Основной план: [RUST-MIGRATION-PLAN.md](RUST-MIGRATION-PLAN.md).

Проверенный Linux результат: **61 Rust-тест и 131 внешняя проверка release executable прошли**; fmt, Clippy, TypeScript typecheck и lint также прошли. Release artifact текущего среза — **7 055 080 bytes (6,728 MiB)**. Точные revision/hash, raw reports, SQLite profile и ограничения измерений сохранены в [Linux evidence](evidence/rust-r1/linux/README.md).

## Реализованный интерфейс

Корневой Cargo workspace содержит только `stgraph-core` и `stgraph-app`; `trust-platform` остаётся отдельным закреплённым submodule. Toolchain — Rust 1.100.1, edition 2024. Версии прямых зависимостей закреплены точно, транзитивный граф — в Cargo.lock.

| Поверхность | Что работает сейчас | Граница проверки |
|---|---|---|
| MCP | initialize, version negotiation, tools/list, resources/list, ping; инструменты `references`, `call_hierarchy`, `get_version`, `reset_graph` | В списке и `get_version.features` ровно четыре реализованных инструмента. Остальные 17 не объявлены готовыми. |
| Ресурсы | `st://files/list`, включая исходные timestamp/поля и ограничение списка | Остальные static/template resource reads ещё не перенесены. Поле `resourceTemplates` сохраняется; SDK integration test проверяет также непустые три templates. |
| SQLite | Реальная v5 DB, legacy cleanup v3, v4→v5, queries, reset, backup, cancellation, close | Snapshot publication и остальные repositories относятся к R2. Нет имитации индекса через заранее встроенные ответы. |
| HTTP | Порты 61131–61200 на loopback, `/healthz`, встроенные реальные Vite assets, MIME, HTTP SPA fallback, API/assets 404, discovery files | WS и action endpoints возвращают явный 501. Рабочие analytics, index/export actions и browser suite на Rust остаются R4. |
| CLI | no-args/serve, help, version и проверенные legacy ошибки | Выполнение `export-obsidian` пока явно завершается ошибкой. Справка сохранена как контракт; успешная операция не имитируется. |
| LSP | Ограниченный Content-Length codec, request book, UTF-16 boundary, child owner и bounded shutdown | Проверяется переносимым fake child. Настоящий Trust, readiness, diagnostics и индексирование — R3. |

Реальный маршрут инструментов: MCP codec → typed application operation → workspace → выделенный SQLite thread → presentation. Blocking SQL не выполняется в Tokio worker. Reset проходит через отдельную ограниченную очередь мутаций workspace. Pure core сейчас содержит UTF-16 index; будущие domain/graph/page models ещё не объявлены реализованными.

## Сохранение внешнего контракта

[Corpus](../test/fixtures/rust-migration/README.md) записан с работающего Bun baseline `85296773d02bd1dd9ac0df482e27b785be55faa1`. Он включает 21 advertised schema, принимаемые codecs всех инструментов, реальные protocol exchanges, CLI stdout/stderr и seeded v5 DB. Проверка provenance подтверждает отсутствие изменений production source между этим baseline и исходным main для начала Rust-работы.

Внешний [replay](../scripts/verify-rust-r1.py) восстанавливает captured schema/строки в отдельном workspace и запускает собранный Rust executable. В runtime PATH отсутствуют Bun/Node, Trust намеренно недоступен. Query/reset path не требует анализатора. Для текущего среза каталог отфильтрован по четырём инструментам и одному ресурсу; это явная проекция, а не заявление о паритете всех 21 инструментов.

Сравниваются порядок массивов, отсутствующие поля, null, error envelopes и точная внутренняя JSON-строка в `content[].text`. В частности:

- `arguments` omitted, null, string и array остаются разными случаями;
- скрытый `directory` принимается прежним codec, но не добавляется в advertised schema;
- success не получает навязанных `type`, `structuredContent` или `isError:false`;
- tool validation error, JSON-RPC error и бизнес-ответ `success:false` сохраняют разные envelopes;
- старое protocol negotiation и ошибка неизвестного метода воспроизводятся;
- resource DTO сохраняет IDs/абсолютные пути, а tool presentation применяет прежние правила удаления вложенных полей и нормализации пути.

`CompatService` использует публичный `rmcp::Service`/`CustomResult`. `LegacyTransport` использует bounded SDK codec и сохраняет argument presence до десериализации SDK. Это локальные адаптеры без fork SDK и без исправления готовых stdout JSON-строк. Progress token 0 и string проверены через реальный SDK server и raw duplex client.

Решения и наблюдения для остальных режимов находятся в [RUST-R1-CONTRACT-DECISIONS.md](RUST-R1-CONTRACT-DECISIONS.md). Строки со статусом «предлагается» остаются предметом закрытия R1; наличие файла не превращает их в принятый новый интерфейс.

## Владение ресурсами и проверенные отказы

SQLite connection создаётся и закрывается одним owner thread. Доступны типизированные jobs через bounded queue; raw SQL не выдаётся MCP handlers. Progress hook принадлежит текущей job и снимается до следующей. Поздняя отмена не меняет уже committed результат, а потеря receiver не превращает принятую job в неизвестную транзакцию. Backup использует SQLite API и включает данные живого WAL; существующий target не перезаписывается.

Workspace registry ограничен восемью владельцами. Конкурентные открытия одного canonical path разделяют один startup. Presentation получает отдельно captured lexical path: Windows canonical `\\?\` prefix и symlink identity не должны незаметно менять публичные строки. Failed startup допускает повтор после исправления и не исчерпывает registry. Общий owned shutdown дожидается startup, coordinator и DB close; отмена отдельного ожидающего не отменяет cleanup и не заставляет второго вернуть успех раньше закрытия БД.

HTTP startup публикует port/url через staged same-directory replacement. При частичном сбое восстанавливаются прежние bytes. Shutdown сначала останавливает listener, затем восстанавливает только собственное текущее содержимое discovery files; более поздние чужие записи сохраняются. Cleanup стартует в отдельной owned task, поэтому отмена ожидающего не оставляет файлы. Graceful HTTP shutdown имеет отдельный deadline и abort/join fallback.

LSP codec проверяет размеры header/body до reserve, явный вид envelope и UTF-8 byte length. Request book различает numeric и string IDs, входящие и исходящие запросы, поколения и late replies. ManagedChild выполняет shutdown/exit, отвечает на server requests во время закрытия, ограничивает stderr и при необходимости делает kill + wait. Это ещё не concurrent LspSession actor для индексации.

## Воспроизводимая сборка и проверки

Нужны закреплённый Rust toolchain, C compiler для bundled SQLite, Bun 1.4.5 для сборки UI и Python 3.12+ для внешнего replay. Bun/Node не нужны собранному Rust-срезу во время работы.

Из корня репозитория в PowerShell:

```powershell
Push-Location src/ui
bun install --frozen-lockfile
bun run build
Pop-Location
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --target x86_64-pc-windows-msvc -- -D warnings
cargo test --workspace --locked --target x86_64-pc-windows-msvc
cargo build --locked --release --target x86_64-pc-windows-msvc -p stgraph-app
python scripts/verify-rust-r1.py target/x86_64-pc-windows-msvc/release/st-graph-rag-mcp.exe --evidence artifacts/contract-replay.json
```

На Linux UI собирается теми же двумя Bun-командами из `src/ui`; Cargo target — `x86_64-unknown-linux-gnu`, executable не имеет `.exe`. Для native локальной сборки допустимо не указывать `--target`; тогда бинарник находится в `target/release/`.

`build.rs` требует реальный `src/ui/dist/index.html`; пустой asset fallback отсутствует. Bundled UI фиксируется в artifact на этапе компиляции. После изменения UI его нужно пересобрать перед Cargo.

| Проверка | Где находится |
|---|---|
| Legacy protocol/CLI/HTTP и запуск без JS runtime | `scripts/verify-rust-r1.py`, `test/fixtures/rust-migration/` |
| SDK extensions, argument presence, progress token | `crates/stgraph-app/tests/mcp_contract.rs` |
| DB schema/query/reset/migrations/backup и transactional cancellation | `crates/stgraph-app/tests/store_contract.rs`, `crates/stgraph-app/src/store/tests.rs` |
| Concurrent startup, retry, shutdown cancellation, logical path | `crates/stgraph-app/tests/workspace_contract.rs`, `src/workspace.rs` |
| Port-file rollback/ownership, listener release, request pre-cancel | `crates/stgraph-app/tests/http_lifecycle.rs` |
| Framing, IDs, deadlines, child lifecycle, UTF-16 | `crates/stgraph-app/tests/lsp_protocol.rs`, `lsp_process.rs`, `crates/stgraph-core/src/source.rs` |
| Askama/regex/tempfile/URI/WalkDir/Clap/body limit API probes | `crates/stgraph-app/tests/dependency_mechanisms.rs` |

Отдельный [Rust CI](../.github/workflows/rust-ci.yml) выполняет fmt, Clippy, tests, release build и внешний replay на Windows/Linux. Он публикует разработческий binary, contract report, SQLite compile options, фактическое feature tree и build/dependency inventory. Существующий Bun production CI сохраняет свою область проверки. Библиотечные probes не считаются реализацией exporter recovery, search flags или продукта целиком.

## Что ещё блокирует завершение R1

1. Подтверждённые результаты Windows runner, включая native dependencies/CRT и release packaging. Локальные Linux проверки не заменяют Windows evidence.
2. Окончательные D-* таблицы expected old/new для поиска, входных чисел, workspace, URI, pagination, FSM и экспорта. Часть решений пока предлагается, а не принимается молча.
3. Полный source decoding/hash corpus: BOM, invalid UTF-8 replacement, file snapshot revision. Pure UTF-16 test не доказывает весь baseline source reader.
4. Signal shutdown при открытом stdin на Windows. На Linux piped stdio использует SDK `stdio_pipes`; fallback blocking stdin на других платформах ещё требует отдельного решения/проверки. EOF cleanup уже входит в replay.
5. Расширение malformed MCP frame corpus: invalid JSON/oversized frame и восстановление следующего запроса. Текущее закрытие transport при frame error не объявляется полным legacy parity.
6. Полный browser gate на Rust, настоящий Trust и экспорт не входят в этот срез. HTTP SPA fallback не доказывает reload глубокого browser route при относительных Vite assets. Эти продуктовые проверки остаются R3–R5.
7. Release dependency/license/security review и парные повторяемые performance measurements. Package inventory и единичные timing/RSS samples не заменяют аудит или benchmark.

Следующий пакет: закрыть оставшиеся R1 mechanism/contract gates, затем расширять R2 repositories и атомарную per-file publication по уже записанному corpus. Production/OpenCode переключаются только после R5/R6.
