# Основной стек Rust-бэкенда

Дата исследования: 7 декабря 2026 года. Статус: точные версии разрешены в Cargo.lock; механизмы R1 и работающий вертикальный срез проверены на Windows/Linux. Build/dependency inventory, SQLite compile options, native imports и measured artifacts сохранены в [CI evidence](evidence/rust-r1/ci-47757105494/README.md). Полная реализация продукта и security/license audit поставки продолжаются; [состояние миграции](RUST-R1-IMPLEMENTATION.md).

База сравнения — [`85296773d02bd1dd9ac0df482e27b785be55faa1`](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/commit/85296773d02bd1dd9ac0df482e27b785be55faa1), уже с единым Bun executable. Связанные документы: [план миграции](RUST-MIGRATION-PLAN.md), [архитектура](RUST-BACKEND-ARCHITECTURE.md), [матрица полного функционального соответствия](RUST-PARITY-MATRIX.md).

## 1. Что выбрано и что доказано

Основной вариант — Rust-приложение на Tokio, официальный MCP SDK `rmcp`, Axum для dashboard, **`rusqlite` с bundled SQLite**, отдельный поток-владелец БД, типы сообщений `lsp-server`/`lsp-types` и ограниченный LSP transport adapter, Askama для Markdown, `include_dir` для UI и SQL. Trust LSP остаётся отдельным закреплённым Rust executable. Эти решения не оставлены как перечень равноправных альтернатив.

Для исследования прочитаны метаданные опубликованных версий через crates.io API и исходники соответствующих `.crate`-архивов, включая нормализованные `Cargo.toml`. Это позволяет отличить опубликованный пакет от README, ветки `main` или устаревшего результата поиска `latest`. Например, опубликованный `rusqlite 0.43.0` действительно указывает MSRV `1.89.0` и native-зависимость `libsqlite3-sys 0.40.0`; несовпадающий номер в другом снимке GitHub не используется как спецификация. [Метаданные rusqlite](https://crates.io/api/v1/crates/rusqlite/0.43.0), [manifest пакета](https://docs.rs/crate/rusqlite/0.43.0/source/Cargo.toml).

Точные версии таблицы разрешены в [Cargo.lock](../Cargo.lock) и проверяются вместе в настоящем workspace. Runtime использует только необходимые текущему срезу dependencies; Askama, Clap, regex, tower-http, url и walkdir пока являются dev-dependencies с исполняемыми [проверками механизмов](../crates/stgraph-app/tests/dependency_mechanisms.rs). Это подтверждает совместимость выбранных API, но не реализацию поиска, экспортёра или всех CLI режимов. Текущий CLI сохраняет baseline help/errors через явный адаптер. При обнаруженном несовместимом API меняется документированное решение, а не убирается функция продукта.

Добавлена прямая зависимость `jiff = 1.1.0`, `default-features = false`, feature `std`: преобразование SQLite millisecond timestamp в точный ISO UTC с тремя дробными цифрами для `st://files/list`. Результат сравнивается с Bun corpus; дополнительная библиотека дат не вводится. Фактические features, версии SQLite и package/license inventory записываются workflow R1. Наличие inventory не означает завершённый security/license audit.

Первый выбранный toolchain для R1 — **Rust 1.100.1, edition 2024**. Это опубликованный stable release от 27 ноября 2026 года. Его выбор не является заявлением о минимальной версии всего приложения: MSRV отдельной прямой зависимости не доказывает MSRV транзитивного дерева. Для `lsp-server` и `lsp-types` поле `rust-version` в исследованных manifests отсутствует; число вместо него не выдумывается. [Официальный выпуск Rust](https://blog.rust-lang.org/2026/11/27/Rust-1.100.1/).

Для Windows stdio добавлен **`oxabl_sys = 0.2.0`**, только `cfg(windows)`, без default features. Используется опубликованная safe-функция `filesystem::cancel_synchronous_io` над CancelSynchronousIo для живого принадлежащего приложению thread handle; отсутствие текущего I/O (ERROR_NOT_FOUND) не является ошибкой. Цикл cancel/join, сроки, buffers и ответственность за завершение остаются в приложении. Native FFI не переносится в прикладной unsafe-код. Пакет объявляет MIT в Cargo manifest; runtime target-зависимость — уже закреплённый windows-sys 0.61. Полный license/security audit поставки остаётся release gate. [Версия и manifest](https://docs.rs/crate/oxabl_sys/0.2.0/source/Cargo.toml), [проверенный wrapper](https://docs.rs/crate/oxabl_sys/0.2.0/source/src/filesystem.rs).

## 2. Основные зависимости

Features в таблице — выбранный профиль прямой зависимости с `default-features = false`, кроме явно указанного стандартного профиля `tempfile`. `libsqlite3-sys` приходит транзитивно. Cargo объединяет features по графу зависимостей: выключение default у одной записи не запрещает другой зависимости включить тот же feature. Итог проверяется через `cargo tree -e features` по настоящему lockfile, а не выводится только из этой таблицы. [Правила Cargo features](https://doc.rust-lang.org/cargo/reference/features.html).

| Назначение | Пакет и исследованная версия | Заявленный MSRV | Выбранный профиль и граница ответственности |
|---|---|---|---|
| SQLite API | [`rusqlite 0.43.0`](https://docs.rs/crate/rusqlite/0.43.0/source/Cargo.toml) | 1.89.0 | `bundled`, `cache`, `backup`, `hooks`. Один владелец connection, явный SQL, подготовленные запросы, одна транзакция на снимок файла. |
| SQLite engine/FFI | [`libsqlite3-sys 0.40.0`](https://docs.rs/crate/libsqlite3-sys/0.40.0/source/Cargo.toml) | 1.88.0 | Транзитивно через rusqlite, native bundled build; отдельный конкурирующий driver не добавляется. В опубликованном `sqlite3.h` версия SQLite — **3.54.1**. |
| Async runtime | [`tokio 1.54.1`](https://docs.rs/crate/tokio/1.54.1/source/Cargo.toml) | 1.85 | `rt-multi-thread`, `macros`, `sync`, `time`, `process`, `io-util`, `io-std`, `net`, `signal`, `fs`; без `full`. Сеть, процессы, очереди, сроки и управляемые async tasks. |
| Отмена и framing | [`tokio-util 0.7.20`](https://docs.rs/crate/tokio-util/0.7.20/source/Cargo.toml) | 1.85 | `rt`, `codec`: `CancellationToken`, учёт задач и ограниченный LSP `Decoder`/`Encoder`. `compat` для отвергнутого async-lsp не нужен. |
| MCP | [`rmcp 3.12.1`](https://docs.rs/crate/rmcp/3.12.1/source/Cargo.toml) | 1.88 | `server`, `transport-io`; явные schemas/codecs и compatibility service. Не включать client, HTTP/SSE transports, OAuth, skills-fs, request-state и macros без потребности. |
| HTTP и WebSocket | [`axum 0.8.9`](https://docs.rs/crate/axum/0.8.9/source/Cargo.toml) | 1.80 | `http1`, `json`, `query`, `tokio`, `ws`. Один dashboard HTTP server и WS endpoint; без второго web framework, TLS stack или HTTP/2 в локальном режиме. |
| HTTP composition | [`tower 0.5.3`](https://docs.rs/crate/tower/0.5.3/source/Cargo.toml), [`tower-http 0.7.1`](https://docs.rs/crate/tower-http/0.7.1/source/Cargo.toml) | 1.64.0 / 1.65 | Tower: `util`; tower-http: `cors`, `limit`, `trace`. Service composition и существующая CORS-политика, body limits и tracing. Без `full`, filesystem serving, compression и общего retry; повторять мутацию автоматически нельзя. |
| Async streams/sinks | [`futures-util 0.3.34`](https://crates.io/api/v1/crates/futures-util/0.3.34) | 1.71 | `std`, `sink`; `StreamExt`/`SinkExt` для Framed и WS. Собственный executor не нужен. |
| Буферы протокола | [`bytes 1.12.2`](https://crates.io/api/v1/crates/bytes/1.12.2) | 1.57 | `std`; `BytesMut` для bounded codec, без повторного копирования всего потока. |
| DTO/JSON | [`serde 1.0.229`](https://crates.io/api/v1/crates/serde/1.0.229), [`serde_json 1.0.156`](https://crates.io/api/v1/crates/serde_json/1.0.156) | 1.56 / 1.71 | Serde: `std`, `derive`. JSON: `std`, `raw_value`, `preserve_order`. Отдельные принимаемый codec, domain DTO и внешний ответ. `unbounded_depth` не включается. |
| Ошибки | [`thiserror 2.0.21`](https://crates.io/api/v1/crates/thiserror/2.0.21) | 1.77 | `std`; типизированные domain/infrastructure errors. Текст crate error не становится автоматически публичным MCP error. |
| Логи | [`tracing 0.1.44`](https://crates.io/api/v1/crates/tracing/0.1.44), [`tracing-subscriber 0.3.23`](https://crates.io/api/v1/crates/tracing-subscriber/0.3.23) | 1.65.0 / 1.65.0 | `tracing`: `std`, `attributes`; subscriber: `std`, `fmt`, `registry`, `env-filter`, без ANSI. Вывод в stderr, отдельный от MCP stdout и WS events. |
| CLI | [`clap 4.6.10`](https://docs.rs/crate/clap/4.6.10/source/Cargo.toml) | 1.85 | `std`, `derive`, `help`, `usage`, `error-context`; без необязательных цветов и suggestions. Совместимость no-args/serve/export и exit codes обеспечивает CLI adapter. |
| LSP JSON-RPC типы | [`lsp-server 0.10.0`](https://docs.rs/crate/lsp-server/0.10.0/source/Cargo.toml) | Не указан | Используются `Message`, `RequestId`, `Request`, `Response`, `Notification`, `ReqQueue`. Это protocol primitives из rust-analyzer, **не запуск нового language server**. |
| LSP DTO | [`lsp-types 0.97.0`](https://docs.rs/crate/lsp-types/0.97.0/source/Cargo.toml) | Не указан | Без `proposed`. Типы capabilities, positions, diagnostics, hierarchy. Пакет не отвечает за процесс, отмену или корректность UTF-16 преобразований. |
| URI | [`url 2.5.9`](https://crates.io/api/v1/crates/url/2.5.9) | 1.63 | `std`; преобразование файлового пути в URI и обратно на одной границе. В `lsp-types 0.97` используется собственный `Uri`; переход выполняется явно через проверенную строку URI. |
| SHA-256 | [`sha2 0.11.3`](https://crates.io/api/v1/crates/sha2/0.11.3) | 1.88 | Без дополнительных features; исходный snapshot и экспортный cache сохраняют прежний алгоритм и hex-представление. |
| Контролируемые patterns и D-SEARCH | [`regex 1.13.2`](https://docs.rs/crate/regex/1.13.2/source/Cargo.toml) | 1.65 | `std`, `perf`, `unicode`. Явный контракт Rust regex для исправляемого поиска, ограничения компиляции; source scanners сохраняют прежние границы токенов. |
| Обход файлов | [`walkdir 2.5.1`](https://crates.io/api/v1/crates/walkdir/2.5.1) | Не указан | Без дополнительных features. Явные symlink/exclusion правила и предел открытых директорий. Не заменять текущие excludePatterns на другой glob dialect. |
| Markdown templates | [`askama 0.16.1`](https://docs.rs/crate/askama/0.16.1/source/Cargo.toml) | 1.88 | `std`, `derive`; доверенные compile-time templates, `escape = "none"` для Markdown, отдельные функции YAML/wikilink escaping. |
| Встроенные assets | [`include_dir 0.7.4`](https://docs.rs/crate/include_dir/0.7.4/source/Cargo.toml) | 1.64 | Без дополнительных features. Только собранные UI assets и SQL migrations; без metadata/nightly/glob и debug fallback к файловой системе. |
| Временные файлы/публикация | [`tempfile 3.27.0`](https://docs.rs/crate/tempfile/3.27.0/source/Cargo.toml) | 1.63 | Стандартный профиль; `new_in(target_parent)`, запись, `sync_all`, `persist`, освобождение возвращённого handle. Ошибки обрабатываются; никаких delete-before-replace. |

Вызов `server` у rmcp сам включает `schemars`, transport support и другие необходимые транзитивные features. Это не означает, что schemas приложения следует автоматически генерировать из Rust DTO: принимаемый контракт и advertised schema здесь различаются. Аналогично bundled SQLite не означает отсутствие C-кода: используется оригинальный native engine. [rmcp manifest](https://docs.rs/crate/rmcp/3.12.1/source/Cargo.toml), [SQLite header](https://docs.rs/crate/libsqlite3-sys/0.40.0/source/sqlite3/sqlite3.h).

## 3. Почему выбран rusqlite

Нужен существующий SQLite-файл v5, действующие таблицы, триггеры, `UPSERT`, recursive CTE, FK/WAL, NOCASE/LIKE, стабильные IDs и единая транзакционная публикация definitions/references/edges/hash/diagnostics. Выбор языка драйвера не даёт права менять эти инварианты. `rusqlite` предоставляет прямой доступ к upstream SQLite без дополнительной модели данных и сетевого сервиса. [Connection API](https://docs.rs/rusqlite/0.43.0/rusqlite/struct.Connection.html), [transaction API](https://docs.rs/rusqlite/0.43.0/rusqlite/struct.Transaction.html).

| Вариант | Что он даёт | Решение для этого проекта |
|---|---|---|
| **rusqlite + bundled SQLite** | Оригинальный SQLite engine, явное управление connection/transaction/statements, backup и progress hooks | **Основной.** Прямо соответствует синхронной публикации одного снимка и контролируемому владельцу БД. |
| [SQLx 0.9.1](https://docs.rs/crate/sqlx/0.9.1/source/README.md) | Async API, несколько SQL engines, pool, дополнительные макросы и migrations; SQLite driver также вызывает native SQLite | Не выбран. SQLx способен решать эту задачу, но не убирает синхронную природу SQLite и не заменяет очередь публикации workspace. Здесь предпочтительно прямое управление connection без второго слоя scheduling/pooling. |
| [libsql 0.10.0](https://docs.rs/crate/libsql/0.10.0/source/Cargo.toml) | Локальный libSQL core и опциональные remote/replication/sync возможности | Не выбран. Это изменение engine/fork и модели возможностей, для которого нет продуктовой необходимости. Не является способом сделать существующий SQLite «полностью Rust». |
| [Turso 0.8.4](https://docs.rs/crate/turso/0.8.4/source/README.md), Rust SQLite-compatible engine | Другая реализация SQLite-совместимой БД с собственными async API и транзакционным механизмом | Не выбран. Заявленная SQLite compatibility не доказывает round trip нашей v5 БД, точную семантику триггеров/CTE/NOCASE, WAL и crash recovery. Перенос backend не совмещается с переносом database engine. |

Это не сравнительный benchmark и не утверждение, что отвергнутые варианты неработоспособны. Сохраняется наиболее прямая связь с действующим storage contract. Сам SQLite написан на C; его включение в Rust binary через поддерживаемый native binding — осознанная архитектура, а не временная заглушка.

### Поток-владелец и транзакции

`rusqlite::Connection` имеет `Send`, но не `Sync`. Connection создаётся, используется и закрывается внутри одного выделенного `std::thread` на открытый workspace. Async слой передаёт типизированные команды через ограниченный Tokio `mpsc`; результат возвращается через `oneshot`. Ни connection, ни borrowed rows/statements не выходят в MCP/HTTP tasks. Ограничиваются число workspace, число принятых jobs и суммарный размер поставленных в очередь snapshots. [Connection source](https://docs.rs/crate/rusqlite/0.43.0/source/src/lib.rs), [Tokio mpsc](https://docs.rs/tokio/1.54.1/tokio/sync/mpsc/index.html).

Очередь мутаций workspace сериализует полный workflow, включая LSP. DB owner выполняет короткие SQL-команды: во время ожидания LSP он может обслужить запрос к последнему опубликованному состоянию. Команда публикации целиком выполняется одним вызовом владельца с одной `rusqlite::Transaction`; подоперации получают эту transaction и не начинают свои независимые транзакции. Несколько SELECT одной проекции также читаются согласованно. Длительное render/write vault происходит после освобождения read snapshot.

`spawn_blocking` не используется как бесконечный DB event loop. По документации Tokio начавшаяся blocking task не отменяется через `abort`, а `shutdown_timeout` только прекращает ожидание. Удаление future/oneshot receiver тоже не прекращает SQLite job. Постоянному владельцу нужен настоящий thread; его завершение подтверждается только после окончания текущей операции, закрытия statements/connection и `join`. Само ожидание thread join не блокирует Tokio worker: его выполняют через конечную blocking-задачу после сигнала остановки. [Tokio blocking lifecycle](https://docs.rs/tokio/1.54.1/tokio/task/fn.spawn_blocking.html).

### Отмена SQLite job

Выбран feature `hooks`: `progress_handler` может прервать запрос, вернув `true`. Callback читает флаг отмены **конкретного текущего job**, не выполняет SQL и не ждёт async. Владелец устанавливает callback перед выполнением и снимает до допуска следующей команды, включая ошибочные пути. Deadline/budget проверяется также между statements; `busy_timeout` ограничен. После rollback результат отмены возвращается явно. [Progress handler](https://docs.rs/rusqlite/0.43.0/rusqlite/struct.Connection.html#method.progress_handler), [hooks source](https://docs.rs/crate/rusqlite/0.43.0/source/src/hooks/mod.rs).

Нельзя отдавать общий `InterruptHandle` произвольным клиентским futures: поздняя отмена предыдущего запроса может попасть в уже выполняющийся следующий. Если interrupt понадобится, право его вызова привязывается к active job/generation отдельным проверяемым протоколом. Базовое решение использует scoped progress callback. Отмена после успешного commit не объявляется rollback.

Features `cache` и `backup` имеют конкретное назначение: prepared-statement cache и согласованная копия БД. `load_extension`, SQLCipher, `modern-full`, виртуальные таблицы и новый ORM не добавляются. Переход на выбранный bundled SQLite всё равно требует записи `sqlite_version()`, `sqlite_source_id()` и compile options обеих реализаций: одинаковое имя engine не доказывает идентичность его сборок.

## 4. MCP: официальный SDK с явной границей совместимости

`rmcp` выбран окончательно как transport/service SDK. Однако его удобные macros и typed result не являются спецификацией существующего сервера. Для инструментов нужны ручные definitions и codec, сохраняющие скрытый `directory`, отдельную strictness, defaults, omission/null, JSON в `content[].text`, `isError`, сокращённые типы и преобразование путей. Resource responses сохраняют собственную проекцию. [Официальный Rust SDK](https://github.com/modelcontextprotocol/rust-sdk), [ServerHandler опубликованной версии](https://docs.rs/crate/rmcp/3.12.1/source/src/handler/server.rs).

У baseline есть конкретное нестандартное поведение: `resources/list` возвращает и `resources`, и `resourceTemplates`. Обычный `ListResourcesResult` rmcp не представляет второе поле. Решение проверено на публичных API **именно `rmcp 3.12.1`**:

1. Внешний `CompatService<H>` реализует `Service<RoleServer>`, а не одновременно `ServerHandler` с конфликтующим blanket impl.
2. Для `ListResourcesRequest` строится свой типизированный `LegacyListResources` DTO с обоими полями.
3. DTO сериализуется в `Value` и возвращается как `ServerResult::CustomResult(CustomResult(value))`. `CustomResult` сериализуется прозрачно; `ServerResult` — untagged union.
4. Остальные requests/notifications, сведения о сервере и список поддерживаемых версий протокола делегируются внутреннему service. Cancellation/progress context не теряется.

Это локальная граница сериализации на поддерживаемом extension point: без форка SDK, подмены строк JSON или переноса шаблонов в другой endpoint вместо старого ответа. Наличие API подтверждено чтением source, но round trip с реальным MCP client остаётся обязательной проверкой R1. [Service API](https://docs.rs/crate/rmcp/3.12.1/source/src/service.rs), [CustomResult/ServerResult](https://docs.rs/crate/rmcp/3.12.1/source/src/model.rs).

Отдельно проверяются `_meta.progressToken` с числом `0`, строковые tokens, `notifications/progress`, errors и initialization/capabilities. Удобный derive `JsonSchema` не должен закрыть принимаемый codec опубликованной схемой, из которой намеренно удалён `directory`.

## 5. LSP: готовые protocol primitives и узкий управляемый adapter

Основной выбор — `lsp-server 0.10.0` + `lsp-types 0.97.0` + `tokio-util::codec`, с процессом Trust LSP под управлением Tokio. Несмотря на название `lsp-server`, используются только симметричные типы JSON-RPC и request bookkeeping. `Connection::stdio()` обслуживает stdio самого приложения и здесь не подходит: эти потоки заняты MCP. Дочерние stdin/stdout/stderr принадлежат отдельному LSP owner.

Публичный `ReqQueue` имеет раздельные incoming/outgoing таблицы. `outgoing.register` возвращает `Request` с доступным ID; `outgoing.complete(id)` удаляет ожидающий запрос. Поэтому timeout/cancel может убрать pending entry, отправить `$/cancelRequest` с точным ID и игнорировать поздний ответ. Строковый ID и числовой `0` различаются; встречный запрос сервера не становится ответом на клиентский запрос с тем же ID. У numeric ID этого crate тип `i32`: owner предотвращает переполнение и переиспользование, а поколение перезапуска отделяет старые ответы. [Request queue](https://docs.rs/crate/lsp-server/0.10.0/source/src/req_queue.rs), [Message и RequestId](https://docs.rs/crate/lsp-server/0.10.0/source/src/msg.rs).

Наш transport adapter ограничен следующими задачами:

- `Decoder` проверяет предел заголовка и `Content-Length` **до** выделения body buffer; обрабатывает частичные и склеенные frames, EOF и невалидные длины.
- `Encoder` формирует типизированный JSON-RPC envelope с `jsonrpc: "2.0"`; длина считается по UTF-8 bytes. Простая сериализация `lsp_server::Message` сама поле `jsonrpc` не добавляет: это видно в source `Message::write`.
- Один writer сериализует frames из ограниченной очереди. Pending requests, входящие запросы, исходящие notifications и stderr tail имеют самостоятельные пределы. Ответы сервера обрабатываются reader loop независимо от занятой очереди индексации.
- `shutdown`/`exit`, timeout, cancel и process exit завершают requests наблюдаемым результатом. Единственный владелец ожидает `Child::wait`; `kill` или `kill_on_drop` не заменяют подтверждённое завершение.

Не используются `Message::read` с неограниченным выделением body, `Connection::memory()` с unbounded channels или ready-made server handshake. Здесь не появляется универсальный RPC framework: один codec и один process/client owner обслуживают известный Trust LSP. [Tokio codec](https://docs.rs/tokio-util/0.7.20/tokio_util/codec/index.html), [Tokio Child](https://docs.rs/tokio/1.54.1/tokio/process/struct.Child.html).

### Почему не async-lsp или tower-lsp

`async-lsp 0.2.4` действительно поддерживает language client и `MainLoop::new_client`; он не был отвергнут из-за названия. Проверенный source показал препятствия для нужных гарантий: внутренняя `mpsc::unbounded`, body allocation из `Content-Length` без cap, скрытое назначение outgoing ID и request future, Drop которого не удаляет pending map и не отправляет cancellation. Внешняя bounded queue не исправляет это автоматически. `tower-lsp` — server framework, а не готовый клиент дочернего Trust LSP. Ни один из них не включается в основной стек. [Исходники async-lsp 0.2.4](https://docs.rs/crate/async-lsp/0.2.4/source/src/lib.rs), [его настоящий client example](https://docs.rs/crate/async-lsp/0.2.4/source/examples/client_builder.rs).

`lsp-types` задаёт DTO, но не решает позиции и файловую identity. Собственный небольшой line index переводит UTF-16 offsets ↔ byte offsets; source snapshot/hash согласованы. URI conversion, UNC, drive case, short Windows paths и удалённые файлы проверяются отдельно. Безусловный `canonicalize` после удаления способен вернуть исходную ошибку stale target. Обход с retirement LSP после удалений сохраняется до подтверждённого исправления закреплённого Trust.

## 6. Поиск, шаблоны, UI и файлы

### Regex — явно исправляемый контракт

В baseline `search.caseSensitive` и `search.useRegex` принимаются схемой, но фактически не применяются handler. Это дефект, который обязательная дельта **D-SEARCH-FLAGS** исправляет до выпуска Rust. Нельзя объявить унаследованной ECMAScript-совместимость, которой реализация не предоставляла. [Handler baseline](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/mcp/handlers/core.ts).

Выбран **Rust regex syntax** библиотеки `regex 1.13.2`. Значения defaults `(useRegex=false, caseSensitive=false)` сохраняют baseline LIKE-путь. Новые режимы действительно применяют оба flags; matching выполняется до итогового limit/pagination. Неподдержанный или невалидный pattern получает ясную validation error, без substring fallback и без фиктивно пустого успешного результата. Отдельные fixtures фиксируют новый контракт. [Regex syntax и сложность](https://docs.rs/regex/1.13.2/regex/).

Задаются предел длины pattern, `RegexBuilder` size limits, размер проверяемого текста и budget всего запроса. Отмена проверяется между ограниченными batches строк; таймаут future не объявляется принудительной остановкой уже запущенной синхронной функции. Автоматический движок даёт предсказуемую стоимость `O(m·n)` для поиска; число строк и размер pattern всё равно учитываются. [RegexBuilder](https://docs.rs/regex/1.13.2/regex/struct.RegexBuilder.html).

`regress` и `fancy-regex` не включаются: дополнительные backtracking/ECMAScript/Oniguruma возможности не являются унаследованной реализованной функцией этого API, а потребовали бы другого execution-budget контракта. Недоступные lookaround/backreference конструкции перечисляются в документации нового regex режима как validation errors. Это явное определение исправленной функции, а не скрытое изменение работающего ECMAScript engine. Для фиксированного lexical pattern вызовов с negative lookbehind используется простой scanner с проверкой предыдущего символа; comment/string masking и исходные позиции проверяются golden fixtures. [Сравнение regex и regress](https://docs.rs/regress/0.12.0/regress/).

### Askama и include_dir

Askama выбрана вместо MiniJinja: все три группы Markdown templates известны при сборке, их можно проверять компилятором и рендерить из типизированных page models. Runtime template loading и пользовательский template language не требуются. `escape = "none"` предотвращает HTML escaping Markdown, но не отменяет отдельные правила YAML quotes, filename/wikilink escaping и source fences. Сначала рендерится полный buffer, затем начинается файловая публикация. [Askama Template](https://docs.rs/askama/0.16.1/askama/derive.Template.html), [MiniJinja для сравнения](https://docs.rs/minijinja/3.1.0/minijinja/).

`include_dir` выбран для байтов собранного UI и SQL migrations. Он всегда встраивает файлы в executable; относительные пути заменяются выражением с `$CARGO_MANIFEST_DIR`/`$OUT_DIR`. Raw templates не встраиваются второй копией без runtime use: Askama уже компилирует их. `rust-embed` тоже умеет embedding, но его стандартное различие release embedding/dev filesystem здесь не нужно. [include_dir](https://docs.rs/include_dir/0.7.4/include_dir/), [rust-embed](https://docs.rs/rust-embed/8.14.0/rust_embed/).

Axum сохраняет HTTP методы, CORS, payloads, SPA fallback и WS replay существующего dashboard. `max_message_size`, `max_frame_size`, `max_write_buffer_size` устанавливаются явно; ограниченная очередь каждого клиента и состояние задания остаются ответственностью приложения. Закрытие HTTP server не считается доказательством завершения upgraded WS tasks. [WebSocketUpgrade API](https://docs.rs/axum/0.8.9/axum/extract/ws/struct.WebSocketUpgrade.html).

Tower layers используются только для HTTP concerns. Body-limit/CORS error responses и preflight сравниваются с внешним контрактом; default middleware response не становится API случайно. Middleware timeout не заменяет token/commit-result протокол приложения. Командный admission, повторная попытка индексирования и отмена SQLite остаются у их владельцев. [Tower HTTP features](https://docs.rs/crate/tower-http/0.7.1/source/Cargo.toml).

### Согласованная файловая публикация

Выбран конкретный порядок: `tempfile::NamedTempFile::new_in(target_parent)` → запись полного buffer с проверкой ошибок → flush и `as_file().sync_all()` → `persist(target)` → освобождение возвращённого file handle. `NamedTempFile::close()` до `persist` вызывать нельзя: он удаляет временный файл. `PersistError` сохраняет tempfile для наблюдаемой обработки неуспеха. Для нового target используется `persist_noclobber`, чтобы неожиданно появившийся чужой файл не был перезаписан; replacement допустим для проверенного owned target. Export jobs одного vault сериализованы. [NamedTempFile API](https://docs.rs/tempfile/3.27.0/tempfile/struct.NamedTempFile.html).

Ошибка не должна предварительно удалять рабочий target. Новое файловое поведение проверяется отдельно от byte parity Markdown: current exporter использует прямые записи. В [архитектуре экспорта](RUST-BACKEND-ARCHITECTURE.md) выбран ограниченный типизированный intent journal с сохранёнными staged bytes до изменения страниц. Recovery отличает уже записанный desired hash от прежнего expected hash и внешнего конфликта. Authoritative manifest фиксируется после страниц, legacy cache восстанавливается из manifest; journal удаляется после обоих шагов. Весь vault не становится одной транзакцией.

Обязательная **D-EXPORT-REPAIR** восстанавливает отсутствующие generated pages, даже если их hash сохранился в cache. Несовпадение, не объяснённое прежним/целевым состоянием действующего journal, даёт конфликт incremental export: повреждение нельзя отличить от ручной правки. Явный full может принять наблюдаемый hash известной generated page для замены; unowned файлы не перезаписываются. Переход со старого cache, ownership новых путей, partial publish, staging loss и repair имеют отдельные fixtures. Сериализация собственных export jobs и hash check не являются CAS относительно произвольного внешнего редактора.

Windows replacement, открытый target, диск без места и прерывание между страницами/cache входят в R1/R4 проверку. Документация API не заменяет fault tests выбранного filesystem; обещание долговечности после power loss требует отдельного подтверждения порядка sync. Production не зависит от отдельного `sqlite3.dll`, Bun или Node; Trust LSP остаётся отдельным процессом, а UI build toolchain остаётся build dependency.

## 7. Сборка native SQLite и Windows CRT

`bundled` компилирует SQLite из поставляемого C-source через `cc`. Поэтому Windows build runner требует MSVC C/C++ toolchain и Windows SDK; Linux runner — C compiler/linker. Пользователю готового executable эти инструменты не нужны. `buildtime_bindgen` не выбран: используются подготовленные bindings. [Руководство сборки rusqlite](https://docs.rs/crate/rusqlite/0.43.0/source/README.md), [libsqlite3-sys build script](https://docs.rs/crate/libsqlite3-sys/0.40.0/source/build.rs).

Основная Windows цель — `x86_64-pc-windows-msvc`. Для серверного release выбран static CRT profile через `crt-static`; исследованный `libsqlite3-sys 0.40.0` учитывает этот target feature и вызывает `cc::Build::static_crt(true)` для MSVC. Настройка закреплена в `.cargo/config.toml`. Package gate выполняет dumpbin /DEPENDENTS на Windows и readelf/ldd на Linux, проверяет allowlist системных imports и запускает копию единственного executable в пустом каталоге без Bun/Node в PATH. CI сохраняет raw imports, hash и GLIBC requirement; hosted runner не называется чистой установленной ОС: static SQLite и static CRT не означают отсутствие зависимостей от системных Windows DLL. Для Linux отдельно фиксируются target и минимальная libc среды выполнения. [Rust linkage/CRT](https://doc.rust-lang.org/reference/linkage.html#static-and-dynamic-c-runtimes), [обработка CRT в libsqlite3-sys](https://docs.rs/crate/libsqlite3-sys/0.40.0/source/build.rs).

Размер измеряется в bytes для release executable, отдельно для Trust LSP, дополнительных утилит, debug symbols и ZIP. Ни FFI, ни pure Rust, ни выключение defaults сами по себе не доказывают размер или скорость. Сравнение проводится с однобинарным Bun baseline, чтобы повторно не засчитать уже выполненное удаление второй копии runtime.

## 8. Проверки и инструменты разработки

Эти зависимости не входят в runtime executable:

| Инструмент | Исследованная версия / MSRV | Назначение |
|---|---|---|
| [`proptest`](https://crates.io/api/v1/crates/proptest/1.12.0) | 1.12.0 / 1.88 | `std`, без fork/timeout features без необходимости. Снимки, symbolic resolution, bounded traversals, UTF-16/path corner cases. |
| [`insta`](https://crates.io/api/v1/crates/insta/1.49.0) | 1.49.0 / 1.66.0 | `json`, `redactions`, без цветов. Утверждённые snapshots; нормализация только разрешённых нестабильных полей. CI не переписывает expected автоматически. |
| [`criterion`](https://crates.io/api/v1/crates/criterion/0.8.2) | 0.8.2 / 1.86 | `cargo_bench_support`, без plots/rayon по умолчанию. Локальные алгоритмы и storage; не замена внешнему paired Bun/Rust harness. |
| [`cargo-deny`](https://crates.io/api/v1/crates/cargo-deny/0.22.3) | 0.22.3 / 1.95.0 | Отдельный закреплённый CI executable: advisories, licenses и неожиданные источники/дубли зависимостей по реальному lockfile. |

В R1 фиксируются выбранные toolchain/targets, `Cargo.lock`, фактическое feature tree и compile options SQLite. Последующие проверки используют `--locked`; `--frozen` применим после подготовки доступного cache/vendor. Две версии native SQLite binding с одним Cargo `links` не должны скрыто появиться из добавленного альтернативного driver. Licenses и notices собираются из реально разрешённых пакетов, а не только прямой таблицы. [Cargo reproducibility](https://doc.rust-lang.org/cargo/commands/cargo-build.html#manifest-options), [cargo-deny](https://embarkstudios.github.io/cargo-deny/).

### Условия подтверждения выбранного стека

Следующие условия относятся к полной реализации и выпуску Rust-бэкенда в R2–R6. Завершение R1 подтверждает механизмы и ограниченный работающий срез; перечисленные ниже продуктовые возможности сохраняют свои этапы приёмки.

1. **MCP:** compiled stdio handshake, все tools, advertised/accepted schema differences, error envelopes, progress `0`, старый `resources/list` через `CustomResult` и resource reads проходят внешние fixtures.
2. **SQLite:** настоящая v5 БД, round trip Bun→Rust→Bun на копии, rollback, scoped cancel, queued cancel, FK/WAL, migrations и Windows close/rename/delete. Отмена клиента не оставляет скрыто работающий job или успешный hash неполного снимка.
3. **LSP:** реальный pinned Trust и adversarial framing fixtures; server request во время initialize/analysis, совпадающие incoming/outgoing IDs, поздние ответы, no-reply cancellation, ограниченная память, forced stop и wait. Ни одна optional capability не симулируется пустым успешным результатом.
4. **Продукт:** прежний dashboard/browser suite, один executable с no-args/serve/export, все режимы экспортёра и обязательные corrections матрицы. Дефект baseline не получает статус вечного контракта, а его исправление не маскируется как побочный эффект замены языка.
5. **Поставка:** сборка и smoke точного release artifact на Windows/Linux, проверка runtime dependencies, shutdown без удержанных файлов, размеры и paired measurements с конкретными SHAs.

Только после этих проверок статус меняется на «разрешено lockfile, собрано и проверено». До этого список является конкретным инженерным выбором с проверенными исходными API, а не доказательством завершённого Rust-бэкенда.
