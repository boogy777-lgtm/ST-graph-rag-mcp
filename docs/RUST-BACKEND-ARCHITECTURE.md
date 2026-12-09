# Основная архитектура бэкенда ST Graph RAG на Rust

Дата: 7 декабря 2026 года. Статус: целевая архитектура; первый срез R1 реализуется в `crates/stgraph-core` и `crates/stgraph-app`. [Отчёт R1](RUST-R1-IMPLEMENTATION.md) отделяет работающие компоненты от последующих этапов.

**Rust — основное направление миграции.** [Архитектура Go](GO-BACKEND-ARCHITECTURE.md) сохраняется как исторический материал, а не второй параллельный план реализации. Базовый контракт — [`85296773d02bd1dd9ac0df482e27b785be55faa1`](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/commit/85296773d02bd1dd9ac0df482e27b785be55faa1), уже содержащий единый CLI для MCP и Obsidian export. Закреплённый Trust LSP — `6666e94ca8231ba45d951137b086dabe9f1ab66b`.

Документ определяет устройство реализации. Этапы, переключение и откат описывает [план миграции](RUST-MIGRATION-PLAN.md), точный стек и проверку версий — [зависимости](RUST-DEPENDENCIES.md), полный набор внешних контрактов — [матрица паритета](RUST-PARITY-MATRIX.md). Наличие этих документов не является доказательством уже достигнутого функционального паритета или улучшения производительности.

## 1. Решение и границы

Один native executable `st-graph-rag-mcp` обслуживает MCP stdio, существующий dashboard и CLI export. React/Vite frontend сохраняется и встраивается в executable. SQLite остаётся форматом данных. Trust остаётся отдельным Rust LSP-процессом: совпадение языка не является основанием переносить его compiler frontend внутрь backend или связывать два проекта через внутренние API.

Это осознанная граница. В закреплённом Trust `trust-lsp` — binary crate с закрытыми server/state modules, тогда как публичные HIR/IDE функции не заменяют LSP session, configuration, standard library и capabilities. Кроме того, `TRUST_LSP_PATH` позволяет выбрать внешний совместимый анализатор. Embedded HIR изменил бы этот контракт. Прямое библиотечное переиспользование возможно отдельным проектом; основной план сохраняет один Rust backend executable **плюс совместимый LSP**, а не обещает один файл для всего комплекта. [Trust Cargo manifest](https://github.com/boogy777-lgtm/trust-platform/blob/6666e94ca8231ba45d951137b086dabe9f1ab66b/crates/trust-lsp/Cargo.toml), [LSP main](https://github.com/boogy777-lgtm/trust-platform/blob/6666e94ca8231ba45d951137b086dabe9f1ab66b/crates/trust-lsp/src/main.rs).

Внешний результат должен быть полным функциональным аналогом baseline с явно определёнными исправлениями: все 21 tools, MCP resources, CLI, HTTP/WS, экспорт и сценарии lifecycle проходят общую проверку. Реальные дефекты baseline не объявляются желаемым поведением: обязательные поправки `D-*` из матрицы имеют отдельные versioned fixtures и входят в acceptance до переключения. Нельзя объявить миграцию завершённой, оставив отдельный инструмент в TS/Bun, заменив семантический анализ regex fallback либо скрыв неподдержанный протокол за пустым ответом.

Внутри выбирается обычный Rust: newtypes для разных идентификаторов, `enum` для вариантов, `Option` для отсутствия, `Result` для ошибок, владение для ресурсов и явные преобразования для чистой логики. `match` по закрытому набору команд и короткие проверки предусловий нужны; заменять их callback-цепочками ради запрета `if` не требуется. [Enums в Rust](https://doc.rust-lang.org/book/ch06-01-defining-an-enum.html).

Принятый стек: Tokio, `tokio-util`, официальный `rmcp`, `rusqlite` с bundled SQLite, типы сообщений `lsp-server` и `lsp-types`, Axum WS, Serde, `thiserror`, `tracing`, Clap, Askama, `include_dir`. Конкретные версии/features фиксируются в документе зависимостей, [Cargo.toml](../Cargo.toml) и [Cargo.lock](../Cargo.lock); архитектура не использует случайную latest-версию независимо от этого набора. Ещё не используемые продуктовым кодом библиотеки сначала проверяются в dev-dependencies R1.

## 2. Небольшое число crates и понятные зависимости

В целевой структуре корневой `Cargo.toml` содержит два explicit workspace members: `crates/stgraph-core` и `crates/stgraph-app`. Существующие `package.json` и `src/ui` сосуществуют с ним во время переноса; `trust-platform` явно исключён из workspace и остаётся закреплённым submodule.

| Crate | Состав | Ограничение |
|---|---|---|
| `stgraph-core` | Доменные значения, факты, delta/planning, выбор цели ссылки, алгоритмы графа, модели страниц | Без Tokio, SQLite, SDK транспорта, файлового I/O и чтения env |
| `stgraph-app` | `lib` для application/harness и binary `st-graph-rag-mcp`; modules `workspace`, `indexing`, `store`, `lsp`, `mcp`, `http`, `export`, `buildinfo`, `assets` | Владеет эффектами; adapters вызывают application, не обходят его к БД |

Отдельный crate для каждого repository, trait или transport DTO не нужен. Стабильные публичные API модулей защищают границы внутри application crate. Pure core не знает о JSON envelope MCP и row layout SQL. Транспортные DTO, SQL rows и доменные значения преобразуются на своих границах, без универсального `Value` через весь backend.

```mermaid
flowchart TD
  A["MCP · CLI · HTTP"] --> B["Application operations"]
  B --> C["Workspace owner"]
  B --> D["Pure core"]
  C --> E["Mutation coordinator"]
  E --> F["LSP owner task"]
  E --> G["SQLite owner thread"]
  B --> G
  C --> H["Telemetry hub"]
  G --> I["Owned query snapshots"]
  I --> J["Askama export"]
```

Диаграмма показывает ответственность, а не обязательный набор interfaces. Registry отвечает за выбор обработчика, coordinator — за порядок изменений, Store — за SQL. Никакой из них не является универсальным движком всех операций приложения.

## 3. Типы делают недопустимое состояние явным

### Значения и готовность снимка

Следующий фрагмент описывает будущие типы, а не уже существующий код:

```rust
struct WorkspaceId(PathBuf);
struct EntityId(String);
struct FileKey(String);
struct DocumentVersion(i32);
struct AnalyzerGeneration(u64);

enum DiagnosticsObservation {
    Unknown,
    Published {
        version: Option<DocumentVersion>,
        items: Vec<Diagnostic>,
    },
}

struct FileFacts {
    source: SourceSnapshot,
    definitions: Vec<Definition>,
    edges: Vec<StructuralEdge>,
    references: Vec<SymbolicReference>,
}

struct ReadySnapshot {
    facts: FileFacts,
    diagnostics: PublishedDiagnostics,
}
```

Поля `ReadySnapshot` закрыты. Единственный конструктор принимает подтверждённые symbols/calls и diagnostics и проверяет согласованность доступных source revision/generation. `Unknown` не позволяет создать `ReadySnapshot`: новый hash, факты и диагностика не публикуются, прежний снимок сохраняется целиком, файл остаётся eligible for retry. Подтверждённый пустой diagnostic list очищает предыдущий список в общей транзакции. `version: None` означает versionless publication; `Some(DocumentVersion(0))` — явно переданную версию 0. Ни один случай не подменяется другим.

Это ограниченный typestate через два конкретных типа, а не generic `Pipeline<State, Stage, Effect, Policy>` для каждой стадии. Установленные ограничения versionless diagnostics сохраняются: само наличие публикации не доказывает её соответствие редакции после reopen.

Исходник принадлежит `SourceSnapshot`: неизменяемые bytes/text, hash и таблица переводов позиций. Короткие чистые вычисления заимствуют `&SourceSnapshot`/`&[Definition]`; jobs через канал передают owned значения. `Arc<SourceSnapshot>` допустим при реальном разделении одного снимка несколькими задачами. Копирование всего проекта на файл, `Arc<Mutex<_>>` для каждой сущности и распространение `'static` путём утечки памяти не нужны.

### Функции, методы и traits

| Задача | Выбранный механизм |
|---|---|
| Извлечение локальных фактов, `definition_delta`, `choose_target`, `plan_file_update` | Чистые функции над значениями |
| Call depth, impact, проекции и page models | Отдельные алгоритмы с явно определённой семантикой |
| Запуск/закрытие LSP, admission, SQLite commit, файловая публикация | Методы конкретного владельца |
| Различия MCP инструментов и HTTP маршрутов | Неизменяемый registry typed handlers / Axum router |
| Внутренние команды workspace | `enum MutationCommand` и исчерпывающий `match` |
| Ошибки | Небольшие error enums, `Result`, `?`; внешний формат создаёт adapter |
| Реальная подмена clock, LSP peer или publisher в тесте/платформе | Небольшой trait у потребителя либо function parameter |

Traits не повторяют все методы Store и не вводятся только ради mock каждого struct. `impl Trait` используется для локальной compile-time вариативности; `dyn Trait` — если действительно требуется выбор реализации во время исполнения. Допустима небольшая type erasure в гетерогенном tool registry, но бизнес-операции не принимают `Box<dyn Any>`. Нет custom DI framework, plugin loader, reflection dispatch или исполняемого DSL стадий.

## 4. Внешний контракт и Rust codecs

Сохраняются следующие инструменты:

| Группа | Имена |
|---|---|
| Основные | `index`, `search`, `references`, `call_hierarchy`, `batch_index`, `health` |
| Анализ | `variable_flow`, `fb_instances`, `call_chain`, `global_vars`, `impact_analysis`, `metrics` |
| Дополнительный анализ | `state_machine`, `data_flow_graph` |
| Служебные | `get_version`, `reset_graph` |
| Граф | `list_file_entities`, `get_graph`, `get_entity_source`, `detect_code_clones` |
| Экспорт | `obsidian_export` |

Состав, schemas и поведение берутся из [tool registry](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/mcp/st-tools.ts), [схем baseline](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/mcp/handlers/schemas.ts) и [матрицы паритета](RUST-PARITY-MATRIX.md), а не выводятся из удобного Rust struct.

Публикуемая схема и принимающий codec различаются: `directory` скрыт из `tools/list`, но принимается существующими handlers. Strict validation применяется только там, где она есть в baseline; `#[serde(deny_unknown_fields)]` для всех инструментов изменит контракт. Serde по умолчанию игнорирует неизвестные JSON fields, а `default` задаёт поведение отсутствующего поля — это механизмы реализации, не готовая замена Zod. [Serde container attributes](https://serde.rs/container-attrs.html), [defaults](https://serde.rs/attr-default.html).

На входе codec явно различает missing, `null`, `false`, `0` и пустую строку. Простого `Option<T>` недостаточно там, где missing и null имеют разный смысл: используется проверка присутствия ключа либо локальный `enum Field<T> { Missing, Null, Value(T) }`. Нормализация заканчивается typed request; дальше приложение не повторяет правила JSON validation.

Особенно важны границы JavaScript/Rust:

- JSON `1`, `1.0`, `1e0`, дроби, отрицательные значения и числа за пределами точности JS Number сравниваются с baseline. Rust integer deserializer не должен случайно отвергать допустимую JS integer-форму; `u64` не должен придавать новому API несуществовавшую точность. Conversion выполняется с проверкой, без `as`-обрезания.
- JSON parser, escaped surrogate и invalid UTF-8 проверяются отдельно от доменных строк. Более строгий decoder не объявляется автоматически совместимым; обнаруженная разница становится явным parity gate.
- Порядок arrays, сортировки, cursor, миллисекунды, `[]`/`null`, omitted fields и JSON внутри `content[].text` фиксируются. HashMap iteration не используется как порядок публичного ответа. `serde_json` имеет отдельный `preserve_order` feature; его включение само по себе не воспроизводит все правила JS serialization. [serde_json Value](https://docs.rs/serde_json/latest/serde_json/value/enum.Value.html).
- Source offsets, ASCII/Unicode classes, case folding и word boundaries не переносятся механической заменой JS RegExp на Rust `regex`. Фиксированные extraction patterns проходят fixtures; простой source scanner выражает границы и masking, если regex только скрывает правило. В baseline `search.caseSensitive/useRegex` фактически игнорируются; их исправление — обязательная `D-*` дельта с определённым языком поиска и проверенным движком, а не утверждение о ранее работавшей JS regex-семантике.
- Native `PathBuf` используется для файловой системы, URI/file keys — через явное преобразование. Нельзя менять workspace identity автоматическим `canonicalize`, case folding или lossy string conversion; правила baseline проверяются на Windows drive paths, separator, Unicode, пробелах и symlink-сценариях.

Tool responses сохраняют JSON в `content[].text`, существующий `isError` и тексты/структуры ошибок. Доменные `thiserror` enums не показываются пользователю через случайный `Debug`. `stripInternalFields`, сокращение `type`, нормализация пути и `MCP_ABSOLUTE_PATHS=1` остаются в tool presenter. MCP resources идут отдельным presenter. `_meta.progressToken` string/number, включая `0`, сохраняется в `notifications/progress` независимо от WS telemetry. [Dispatcher](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/mcp/dispatcher.ts), [workspace presentation](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/mcp/workspace-manager.ts).

## 5. MCP: официальный SDK и явная совместимость

`rmcp` выполняет MCP transport/lifecycle. Типизированные application functions регистрируются в одном tool registry: name, description, advertised schema, decoder и bound handler. SDK macros/generation можно использовать там, где они дают тот же wire; автоматически сгенерированная схема не заменяет проверенную. `tools/list` и `get_version.features` читают один состав. Повтор имени — ошибка startup. Tool middleware ограничивается correlation, deadlines, tracing и форматированием ошибки.

Сохраняются два статических ресурса и три шаблона: `st://files/list`, `st://globals`, `st://entity/{name}`, `st://calls/{pouName}`, `st://statechart/{pouName}`. У baseline `resources/list.result` действительно содержит одновременно `resources` и `resourceTemplates`. [Реестр ресурсов](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/mcp/resources/registry.ts).

Для этого выбирается публичная точка расширения SDK: внешний `CompatService<H>` реализует только `Service<RoleServer>`, обрабатывает `ListResourcesRequest` через типизированный `LegacyListResources` DTO и `ServerResult::CustomResult`, остальные requests/notifications/info/protocol versions делегирует внутреннему service. Он не реализует одновременно `ServerHandler`, чтобы не конфликтовать с blanket implementation SDK. Это локальный transport adapter, без ручной склейки JSON строк, патча сериализованного stdout или собственного MCP сервера. Публичные контракты: [Service](https://github.com/modelcontextprotocol/rust-sdk/blob/main/crates/rmcp/src/service.rs), [model](https://github.com/modelcontextprotocol/rust-sdk/blob/main/crates/rmcp/src/model.rs).

Эта стратегия проверяется на **закреплённой версии** rmcp сырым protocol trace, включая negotiation/version shaping. Наличие API в исходниках не считается выполненным acceptance test. Если SDK меняет legacy envelope, этап MCP не принят; поле не удаляется для получения зелёного теста. Все остальные правила совместимости находятся в codecs/presenters, а не в catch-all interceptor, который знает обо всём приложении.

## 6. Workspace, команды и время жизни

### Владение и admission

`WorkspaceManager` владеет реестром workspace handles и состояниями открытия. Одинаковый нормализованный ключ создаёт один owner; параллельные открытия присоединяются к одному результату. Короткий mutex защищает только реестр, без `.await` или I/O под guard. Запрос фиксирует workspace при admission: последующая смена active workspace не меняет его данные и presenter.

Для workspace существует **один `MutationCoordinator`**. Он владеет последовательностью index/full/reset/delete и конфигурационных изменений; использует LSP handle и DB handle. Commands — закрытый `enum` с typed payload и своим `oneshot::Sender<Result<...>>`, а не строковые opcodes и общий `execute(Value)`. Разбор flags создаёт `IndexPolicy`, исключающий противоречивые сочетания. Handler не получает `Connection`.

Канал bounded `tokio::sync::mpsc` ограничивает принятые команды. Отдельно ограничены ожидающие admission requests, объём каждого payload, число workspace и общий параллелизм LSP/CPU/file work. `send().await` без лимита внешних callers не является конечным admission: нельзя создать миллион tasks, каждая из которых ждёт маленький канал. Full/closing выдаёт определённую ошибку через существующий envelope; после закрытия receiver новые jobs не принимаются. [Tokio bounded mpsc](https://docs.rs/tokio/latest/tokio/sync/mpsc/index.html).

Batch занимает одну мутационную операцию: reset не вклинивается между файлами. Атомарность сохраняется по файлу, не по всему проекту. Асинхронный `batch_index` после принятия живёт под token сессии/workspace, а не под сроком жизни HTTP/MCP request future. Abort вызывает token сессии вне очереди, иначе отмена ждала бы отменяемую работу. Поле `maxFilesPerBatch` не превращается в число writers.

Это включает явную дельту `D-CANCEL`: baseline abort допускает завершение текущего файла; целевой Rust дополнительно проверяет отмену внутри source/LSP/CPU work и до публикации. R1 фиксирует checkpoint fixtures и результат уже начатой Tx. Улучшенная отзывчивость не объявляется побайтовым повторением прежнего timing и не позволяет откатить уже committed снимок.

### Отмена и момент изменения данных

| Момент | Действие |
|---|---|
| До admission | Команда не принята, эффектов нет |
| В очереди | Executor проверяет token и возвращает отмену без выполнения |
| Во время source/LSP/CPU work | Подоперации получают cancellation; незавершённый снимок не публикуется |
| DB job принят, но не завершён | Coordinator ждёт фактический исход; исчезновение oneshot receiver не является rollback |
| До успешного commit | Ошибка/отмена приводит к rollback, hash не продвигается |
| После успешного commit | Изменение уже видно; поздняя отмена не превращает его в неуспех снимка |

Точка линеаризации — успешный SQLite commit. При гонке отмены и commit наружу сообщается известный фактический результат, а не автоматически `Cancelled` из победившей ветки `select!`. При потере клиентом ответа повторная индексация обнаружит сохранённый hash. Не следует отменять future owner целиком, пока его DB job может ещё завершить запись.

`CancellationToken` передаёт сигнал; завершение подтверждает join. Все долговременные задачи имеют владельца и входят в его `JoinSet` либо отдельно сохранённый `JoinHandle`; detached `tokio::spawn` не используется для работы с ресурсами workspace. Graceful shutdown сначала сигнализирует, затем дожидается cleanup. `JoinSet::abort_all` и его Drop не выполняют за приложение асинхронный cleanup; после вынужденного abort задачи всё равно join-ятся. [Tokio shutdown](https://tokio.rs/tokio/topics/shutdown), [JoinSet](https://docs.rs/tokio/latest/tokio/task/struct.JoinSet.html).

`Drop` освобождает синхронные Rust-ресурсы и может служить последним guard, но не заменяет `shutdown().await`. Состояния `Open → Closing → Closed` имеют одну shared completion: конкурентные shutdown ждут одного исхода. Порядок: закрыть admission, отменить batch/активные операции, дождаться commit/rollback, завершить LSP и его pumps, остановить DB owner и join thread, закрыть WS/HTTP/transport и подтвердить Closed. При частичном startup владельцы уже созданных ресурсов проходят тот же cleanup.

## 7. SQLite owner thread и атомарная публикация

### Blocking SQL не попадает в Tokio worker

Выбран `rusqlite` с bundled SQLite. `Connection` — `Send`, но `!Sync`; создаётся, настраивается и используется **на одном отдельном `std::thread` workspace**. Async side имеет только `DbHandle`. Bounded Tokio mpsc передаёт задания; owner получает их через `blocking_recv`, результат возвращается oneshot. Connection не оборачивается в общий `Mutex` ради доступа разных async handlers. Для постоянного blocking worker Tokio рекомендует отдельный thread, а не бессрочный `spawn_blocking`. [rusqlite Connection](https://docs.rs/rusqlite/latest/rusqlite/struct.Connection.html), [Tokio blocking guidance](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html).

Методы Store типизированы: `apply_snapshot`, `search`, `graph_snapshot`, `export_snapshot`, `reset`. Query layer получает клонируемый read handle; право отправки mutations принадлежит coordinator и не раздаётся handlers. Внутри допустим один небольшой private executor `call<T>(FnOnce(&mut DbState) -> Result<T>)` для передачи owned задания. В его closure полностью помещается query или вся transaction. Это транспорт на единственного владельца, не generic repository/workflow framework. `Rows`, `Statement`, `Transaction` и references на Connection не выходят в результат; за границу передаются owned DTO. Не строится self-referential struct со Statement, заимствующим свой Connection: применяется cache самой connection и короткие borrows внутри операции.

Read request тоже выполняется целиком в одном job. Несколько SELECT одной логической проекции используют read transaction. Пока coordinator ждёт LSP, DB owner может обслуживать queries по последнему commit. На первом этапе отдельного read pool нет. Он допускается после измерений, с каждым connection на своём owner, ограниченным числом readers и доказанной snapshot/close семантикой.

### Tx, факты и frontier

`apply_snapshot(ReadySnapshot)` создаёт ровно одну `rusqlite::Transaction`. Все шаги получают заимствование этой Tx; Bun nested transaction wrappers не переводятся во вложенные `BEGIN`. LSP и filesystem work завершены до Tx. Ошибка возвращается через `Result`, explicit commit проверяется; незакоммиченная Tx откатывается. [rusqlite Transaction](https://docs.rs/rusqlite/latest/rusqlite/struct.Transaction.html).

В одной транзакции:

1. Прочитать прежние определения изменённого файла и вычислить `definition_delta`.
2. Upsert surviving POU/TYPE rows; удалить только исчезнувшие определения, заменить собственные child rows и структурные рёбра файла.
3. Сохранить исходные символические ссылки, включая unresolved и explicit `target_file`.
4. По индексам выбрать frontier ссылок изменённого файла, затронутых имён и targets; пакетно прочитать кандидатов, применить чистый `choose_target`, изменить только соответствующие resolved edges.
5. Заменить подтверждённые diagnostics и записать успешные source hash/extraction version вместе с остальными данными; commit.

`target_file` — строгая привязка. При её отсутствии разрешён local preference; после фильтров `target_kind=any` предпочитает POU. Только один оставшийся кандидат разрешает ссылку. Исчезнувшая цель оставляет исходную symbolic reference, чтобы появление определения восстановило связь без полного прохода. `INSERT OR REPLACE` для surviving definitions не используется: удаление/вставка нарушает смысл сохранения входящих связей. Не возвращаются global-ID preload и очистка всего графа при изменении одного файла. [UoW baseline](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/storage/unit-of-work.ts), [references](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/storage/symbolic-reference-repository.ts).

### Отмена SQL, закрытие и миграции

Для длинного SQL owner устанавливает progress handler с token **текущего job** и снимает его до следующего job. Поздняя отмена предыдущего request не должна прервать следующий. Нельзя без синхронизации вызывать общий `InterruptHandle` из любого упавшего клиентского future. Busy wait имеет конечный timeout; отмена проверяется также между batches и перед commit. Callback не вызывает async API и не делает SQL re-entry. [rusqlite progress handler](https://docs.rs/rusqlite/latest/rusqlite/struct.Connection.html#method.progress_handler).

Close закрывает admission, разрешает исход уже начатой Tx, завершает pending jobs определённой ошибкой, освобождает statements/cache и проверяет `Connection::close`. Затем async owner ожидает thread join через ограниченную blocking-задачу; `thread.join()` непосредственно на Tokio worker запрещён. Timeout не является доказательством закрытия: успешный Closed выдаётся только после фактического завершения владельца. Отмена `spawn_blocking` не останавливает уже запущенный blocking код.

Owner выполняет и migrations. Сохраняются schema v5, индексы/constraints, path `.code-graph-rag/st-graph.db`, `INDEX_FORMAT_VERSION=2` после [D-SCOPED-IDENTITY](ISSUE-12-SCOPED-IDENTITY.md), top-level storage IDs и сортировки. Nested IDs квалифицируются владельцем; старые snapshots обновляются обычной индексацией даже при прежнем hash. SQL schema, extraction format, app version и analyzer identity независимы; переход на Rust не требует искусственного bump всех версий. PRAGMA WAL, foreign keys, busy timeout и synchronous фиксируются явно, а не берутся из меняющихся defaults драйвера.

TS и Rust не являются одновременными writers одной БД. Differential harness использует штатный SQLite backup либо полностью остановленный и закрытый согласованный snapshot, а не копию одного живого `.db` без WAL. Windows close/reopen/rename/remove проверяет освобождение DB/WAL/SHM handles. Rollback на исходную версию использует сохранённую согласованную копию. [SQLite backup](https://www.sqlite.org/backup.html), [WAL](https://www.sqlite.org/wal.html).

## 8. LSP: типизированные сообщения, ограниченный transport и owner процесса

Выбран узкий клиентский adapter поверх публичных `lsp-server` message/request-ID types и `lsp-types`. `tower-lsp` — server framework и не становится клиентом от смены названия. Готовый `async-lsp` рассмотрен, но не выбран: проверенная версия не обеспечивала нужные cancellation и frame limits. Готовый пакет не освобождает от проверки своих внутренних очередей и lifetime. Подробные основания и версии — в документе зависимостей.

`LspSession` владеет `tokio::process::Child`, поколением процесса, документами, pending requests и задачами чтения/записи. Tokio `FramedRead/FramedWrite` работают с маленьким `Content-Length` codec: header limit, checked length parsing, body limit **до allocation**, UTF-8 bytes для длины, ошибки оборванного/неправильного frame. Готовый `Message` сериализуется в типизированной обёртке `{jsonrpc:"2.0", flattened message}`: самостоятельная Serde-сериализация `lsp-server::Message` не добавляет `jsonrpc`, это делает штатный `Message::write`. Нельзя потерять поле при замене blocking writer своим async codec. Не создаётся универсальный RPC framework и не патчатся JSON строки. Не используются неограниченные очереди `Connection::stdio`: backend stdio принадлежит MCP, а LSP общается через pipes дочернего процесса. [Tokio codec](https://docs.rs/tokio-util/latest/tokio_util/codec/index.html).

Публичный `ReqQueue` используется для независимых incoming/outgoing pending maps: `outgoing.register` возвращает request с выделенным ID, `complete(id)` удаляет запись при response или cancellation. Время жизни и лимит очереди остаются ответственностью owner. Готовый helper заменяет повторную реализацию bookkeeping, но не автоматически обеспечивает deadline или отправку `$/cancelRequest`. [Published request queue](https://docs.rs/crate/lsp-server/0.10.0/source/src/req_queue.rs), [message framing](https://docs.rs/crate/lsp-server/0.10.0/source/src/msg.rs).

### Протокольные инварианты

| Область | Правило |
|---|---|
| Два направления | Наличие method отличает server request/notification от response; ответ сервера не определяется только совпадением ID |
| ID | Числовые/строковые ID, включая 0, сохраняются; incoming и outgoing namespaces независимы |
| Requests | Client ID выделяется до отправки, pending entry получает generation/token; ID не переиспользуется в живом поколении |
| Запись | Один writer отправляет полный frame; lock/permit не удерживается до ответа |
| Server requests | Workspace folders и другие объявленные методы обслуживаются во время initialize/semantic request; reader не ждёт mutation queue |
| Capabilities | Объявляются только реализованные функции; dynamic registration не подтверждается фиктивно; call hierarchy проверяется по capability |
| Timeout/cancel | Pending request удаляется, отправляется `$/cancelRequest`; поздний response не меняет состояние следующего запроса |
| Restart | Старые requests, documents и diagnostics из прежнего поколения не применяются к новому |
| Ограничения | Конечны frame/header size, in-flight requests, incoming handler concurrency и очереди writer/control messages |

Server replies и cancellation не ставятся за семантическую работу, которая ожидает их выполнения. Для control path предусмотрена конечная отдельная ёмкость/приоритет, без starvation обычных сообщений. Response на неизвестный request не потребляет чужой pending entry. Конкретный numeric/string диапазон message types сверяется с LSP и Trust в R1; конверсия с потерей ID недопустима. [LSP 3.17](https://github.com/microsoft/language-server-protocol/blob/gh-pages/_specifications/lsp/3.17/specification.md).

`MethodNotFound` допускает предусмотренный fallback; timeout/semantic error не означает пустой успешный результат. В baseline semantic timeout достигает 300 000 мс после Windows lifecycle fixes: migration не должна незаметно вернуть короткий timeout. Фазовые deadlines и user cancellation ограничивают ожидание явно. Document symbols должны достичь существующего readiness-критерия; принятый снимок повторно используется, без лишнего запроса для parse. Пустые symbols не признаются готовыми до соответствующей публикации diagnostics. [Клиент baseline](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/lsp/client.ts).

### Позиции, исходник и удаление

LSP positions по умолчанию используют UTF-16 code units; Rust `str` хранит UTF-8, byte offset и `chars().count()` не являются LSP character. Один модуль positions переводит line/UTF-16/byte offset и учитывает согласованный `positionEncoding`. CRLF, LF, BOM, кириллица и символ вне BMP проходят fixtures. Нулевая база LSP и сохранённая база source ranges преобразуются один раз. В LSP передаётся полный исходник без удаления комментариев. Masking для локального извлечения обязан сохранять используемые offsets.

Baseline читает UTF-8 в строку и затем хеширует её SHA256: invalid bytes, replacement и BOM нельзя поменять независимым переходом к hash raw bytes. R1 harness фиксирует политику decoding/hash/line positions. UTF-16 semantics входят и в пользовательские pattern/substring contracts, если они реально используются. [Source snapshot](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/st/pipeline/prepare-stage.ts).

После удаления файлов сохраняется retirement текущего Trust-процесса и lazy restart перед следующей необходимой индексацией: pinned Trust удерживает stale sources. Объявить это ненужным из-за Rust frontend/backend нельзя. Отмена обхода возможна только с исправлением Trust и real-LSP delete/rename fresh-equivalence тестом. [Индексатор baseline](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/st/indexer.ts).

### Завершение процесса

Первый shutdown закрывает admission LSP, отменяет/разрешает pending requests, выполняет `shutdown` → `exit` с ограниченным сроком, затем при необходимости kill и `wait`. Только process owner владеет mutable Child и подтверждает его завершение; pumps закрываются и join-ятся. `kill_on_drop(true)` допустим как аварийная защита, но Drop сам по себе не доказывает reaping/освобождение pipes. Tokio Child по умолчанию продолжает работать после Drop; `start_kill` отдельно требует ожидания, тогда как async `kill().await` включает ожидание. [Tokio Child](https://docs.rs/tokio/latest/tokio/process/struct.Child.html).

## 9. Инкрементальная индексация как последовательность значений

Индексация остаётся явным workflow: source snapshot → LSP-ready document → local facts → symbolic references/calls → confirmed diagnostics → `ReadySnapshot` → atomic publish → document cleanup. Следующая стадия принимает результат предыдущей. Таблица из callback стадий, generic middleware на каждый шаг и DSL зависимостей не нужны.

Сначала применяется запрошенный reset, затем skip decisions. Совпадение source hash **и** extraction version позволяет пропустить LSP и публикацию; force/non-incremental режимы обрабатываются по существующей политике, а не автоматически очищают весь граф. Cleanup удалённых файлов и affected symbolic references выполняется через тот же coordinator. Один source read/hash используется во всех стадиях файла.

Внутри общей Tx адресное обновление ограничено per-file facts и dependency frontier; relinking завершается до commit. Это не означает полного semantic invalidation всех callers: в текущей модели frontier основан на именах, ID и сохранённых ссылках. Rust повторяет доказанные свойства и ограничения, а не приписывает графу возможности полноценной incremental compiler database.

No-op run всё ещё перечисляет файлы, читает/хеширует кандидатов и проверяет удаления. Для всего запуска не заявляется `O(changed files)`. Watcher, manifest или более строгий analyzer fingerprint — отдельные изменения с собственным format/invalidation контрактом. После каждой поддержанной мутации canonical snapshot incremental режима сравнивается с fresh rebuild того же набора исходников.

CPU-intensive scan/extraction/graph work и длительные файловые операции имеют ограниченную concurrency. Короткие вычисления выполняются непосредственно; большие — в ограниченном blocking worker с checkpoints отмены. Нельзя заблокировать Tokio worker большим graph traversal или считать, что drop его JoinHandle остановил уже запущенный blocking job. Tokio runtime остаётся механизмом I/O и координации, а не неограниченным thread pool для любого вычисления.

## 10. Графовые запросы с известной стоимостью

| Запрос | Алгоритм и семантика |
|---|---|
| Глобальный `maxCallDepth` | Топологический проход `O(V+E)` на DAG; capped maximum 50. Наличие цикла даёт 50, как текущий capped-walk контракт |
| `call_chain` | Reachability по `(node, depth)`, без размножения одинаковых путей; сохраняются call-site edges/depth. Состояния/вывод ограничены порядком `V·D`/`E·D` |
| Ancestors/descendants | Ancestors child → parent, descendants обратно; dedup node/depth |
| `impact_analysis` | BFS по обратным зависимостям, minimum depth для `(id, rel_type)`; старт исключён; `CONTAINS` только на первом шаге |
| Search, references, lists | Индексируемый SQL там, где допускает предикат, baseline ordering/cursor/NULL semantics и явные D-search corrections |
| Полная graph snapshot/health | Чтение согласованной проекции; полный проход допустим, потому что вопрос глобальный |

Для локального запроса не требуется грузить весь проект: соседства читаются индексированными ограниченными batches. Pure algorithm получает конкретный graph view/query, а не универсальный visitor engine. Внешний `limit` после traversal не является бюджетом traversal; deadline и finite depth проверяются до и во время обхода. Ошибка бюджета не маскируется под полный обрезанный ответ. [Relationship queries](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/storage/relationship-repository.ts), [metrics](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/storage/metrics-repository.ts).

`D-SEARCH-FLAGS` получает явный целевой контракт. Defaults `caseSensitive=false/useRegex=false` сохраняют прежний LIKE. `caseSensitive=true` при выключенном regex использует чистый case-sensitive matcher существующего LIKE pattern языка. `useRegex=true` использует синтаксис выбранного crate `regex`, а не несуществовавший в baseline ECMAScript engine. Неподдержанный pattern — validation error, без fallback на literal/LIKE. Pattern компилируется один раз с ограничениями размера/сложности; фильтр применяется **до** limit/pagination. Regex scan может читать много кандидатов, поэтому выполняется по batches с cancellation и bounded memory, не обещая SQL-index ускорение произвольного regex. Truth matrix комбинаций flags входит в R1. Fancy/backtracking/JS engine для этой функции не добавляется. [Синтаксис и стоимость regex](https://docs.rs/regex/latest/regex/).

Новый graph cache не вводится заранее. Если измерения его оправдают, ключ включает graph revision, параметры и профиль извлечения; revision публикуется вместе с commit. Кэш по одному entity name без revision недопустим. Корректность invalidation проверяется fresh-equivalence, а не только cache hit ratio.

## 11. Dashboard, HTTP и WS

Axum routes используют общий application layer. Сохраняются `/healthz`, `/api/analytics/hotspots`, `/api/analytics/health`, `/api/graph/snapshot`, `/api/actions/index`, `/api/actions/obsidian`, `/ws`, assets и SPA. Baseline последовательно пробует `127.0.0.1:61131..61200` и публикует port file; произвольный ephemeral port не добавляется незаметно. Status, методы, CORS, error payloads и выбранный workspace фиксирует parity matrix. [HTTP/WS baseline](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/telemetry/infrastructure/ws-server.ts).

WS сохраняет `{type:"events",events:[...]}`, replay `{type:"replay",sinceId}`, event IDs, timestamp в миллисекундах, call ID и payloads. Runtime-specific `bunVersion` не заполняется версией rustc: соответствующая обязательная D-дельта задаёт правдивый runtime discriminator/version и синхронное обновление UI. У текущего WS нет готового protocolVersion; его нельзя считать уже существующим механизмом миграции.

Telemetry hub ограничивает queue публикации, retained replay и per-client delivery по count и bytes. Один writer task обслуживает клиента; нет task на событие и сетевого await под hub mutex. Progress можно объединять; медленный клиент получает согласованный gap/replay/snapshot recovery или disconnect с deadline. Изменение протокола recovery оформляется D-fixture. Конечная память не позволяет обещать безусловную доставку каждому клиенту: итог job доступен через состояние session, WS лишь отображает его.

WS tasks принадлежат hub и join-ятся при shutdown отдельно от завершения HTTP accept loop. Пропажа браузера не отменяет indexing. REST query читает последний commit; SQL и экспортный renderer не исполняются на Tokio network worker. Нельзя незаметно превратить `/api/graph/snapshot` в урезанную страницу; paging требует явного API решения и fixture.

## 12. Экспорт и файловая публикация

Выбран Askama: доверенные шаблоны проверяются при компиляции; Markdown использует явно заданный escaping mode, соответствующий baseline. `PouPage`, `TypePage`, `IndexPage` — typed page models. Шаблон форматирует готовые значения, не вызывает DB/LSP/filesystem. Render сначала создаёт полный buffer, затем publisher пишет его. Engine не используется как язык бизнес-правил; `if`/loops внутри представления допустимы.

Store возвращает согласованный owned export snapshot одной read transaction. После materialization Tx освобождается, до длительной записи страниц. Сохраняются YAML/frontmatter, порядок fields, Markdown/newlines, wikilinks, Mermaid, `pous/`, `types/`, `_index.md`, `.code-graph-rag-cache.json`, full/incremental режимы и статистика. Source excerpt берётся из согласованного снимка либо проверяется против индексированного hash; новая политика конфликта определяется fixture. [Exporter baseline](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/obsidian/exporter.ts).

### Принадлежность страницы и сравнение содержимого

Versioned manifest является authoritative checkpoint: хранит принадлежность страниц, последний опубликованный **output hash** и данные для совместимого cache. `.code-graph-rag-cache.json` — производная проекция manifest, а не второй источник истины. Legacy export cache уже содержит SHA256 rendered Markdown по entity ID; этот hash ожидаемого render сам по себе не доказывает актуальные disk bytes, путь и ownership. Indexed source hash — отдельное значение. Переход старых vault задаётся отдельной migration fixture.

Обозначения: `C` — текущий output hash, `L` — last published output hash из manifest, `D` — hash полного desired render. Для известной собственной страницы:

| Наблюдение при подготовке | Действие |
|---|---|
| `C == D`, новый incremental job | Содержимое уже нужное; повторная запись не требуется |
| `C == D`, новый `--full` job | Известная собственная страница переписывается по baseline-контракту; зафиксировать `E = C` |
| `C == L`, но `C != D` | Предыдущая публикация не изменена; можно подготовить замену |
| Target отсутствует | Подготовить восстановление через no-clobber publication |
| `C` отличается от `L` и `D` | Incremental возвращает conflict; по hash нельзя отличить повреждение от ручной правки |
| Тот же mismatch, но явно выбран `--full` | Разрешена замена **известной собственной** страницы; наблюдённый hash записывается как precondition, а не теряется |

Для существующего target без ownership и без действительного publish intent совпадение имени или `C == D` не является автоматическим усыновлением файла. Чужой target не перезаписывается; новая страница создаётся только no-clobber. Коллизии имён, options/profile и две сущности с одним target разрешаются до публикации.

### Ограниченный журнал публикации

Используется один небольшой typed journal на **ограниченный batch страниц**, с пределом числа entries и размера staging. Запись содержит `formatVersion`, `runId`, `mode`, `baseManifestRevision`, `nextManifestRevision`; каждая entry — entity/page key, относительный target path, `lastPublishedHash` или признак нового файла, `expectedBefore: Absent | Hash(E)`, `desiredHash`, staging path и новые manifest/cache metadata. В incremental `E` обычно равен `L`; для разрешённого full overwrite `E` может быть hash ручной правки. Это конкретный протокол export, не универсальный journal engine.

1. Получить единоличное владение exporter над vault и **сначала завершить recovery старого journal**. Только затем читать новый export snapshot и строить следующий batch. Journal не смешивает bytes прежнего render с уже изменившимися исходниками.
2. Записать полные rendered bytes в постоянные staging files с уникальными путями служебного каталога `runId`: `OpenOptions::create_new(true)` → `write_all` → `sync_all`, на Unix также синхронизировать родительский каталог. Unix permissions нового stage — `0600`, как у прежнего `NamedTempFile`. До journal этот новый private файл не опубликован и не нуждается в atomic replace; сбой до intent может оставить игнорируемый orphan. Существующий файл не заменяется. Проверить hashes, зафиксировать и синхронизировать journal **до** первой публикации target. Успешно записанные staging files сохраняются до разрешения journal; обычный error/Drop их не удаляет. Частично созданный файл при ошибке его записи может удаляться, пока intent ещё не опубликован.
3. Перед новой публикацией сверить target с intent: разрешены `C == E` либо отсутствие при `expectedBefore=Absent`. Новый full job выполняет запись и при изначальном `C == E == D`; новый incremental job пропускает уже нужное содержимое согласно таблице. При **recovery старого intent** `C == D` для известного ownership или действительного intent этого пути принимается как завершённый шаг без повторной записи независимо от исходного mode. Иначе recovery продолжает запись только при `C == E` или ожидаемом отсутствии. Любое другое состояние, включая неожиданное отсутствие при `expectedBefore=Hash(E)`, — conflict без продвижения checkpoint. Поэтому новая наблюдаемая правка вне записанных prior/desired состояний конфликтует и в full mode.
4. Для target использовать **новый** `NamedTempFile` рядом с ним: скопировать проверенные staging bytes, проверить запись/flush/`sync_all`, выполнить `persist` для разрешённой замены или `persist_noclobber` для ожидаемо отсутствующего target. Обработать `PersistError`, освободить возвращённый handle; `NamedTempFile::close()` до persist запрещён, потому что удаляет temp file. Staging остаётся доступным для retry; цена дополнительной записи входит в benchmark.
5. Когда все entries batch достигли `D`, опубликовать manifest с `nextManifestRevision`; **затем** пересоздать совместимый cache из этого manifest. Только после обоих шагов удалить journal и его staging. Следующий batch получает новый checkpoint. Весь vault одной транзакцией не становится.

Recovery сравнивает revision manifest с journal. При `baseManifestRevision` повторяются проверки шага 3: уже опубликованные страницы не принимаются за ручные правки, новые файлы распознаются по записанному intent. При `nextManifestRevision` страницы повторно не публикуются: сначала восстанавливается производный cache, затем убираются оставшиеся journal/staging. Неожиданная revision, повреждённый journal или недоступные/повреждённые staging bytes **незавершённого** batch дают явный repair conflict; ownership не угадывается, чужие файлы не удаляются, успешный cache не выдумывается. После уже committed manifest частичный cleanup staging допустим: manifest достаточен для восстановления cache.

### Границы и проверка восстановления

Baseline пишет конечные файлы непосредственно; новая схема является `D-EXPORT-ATOMIC`/`D-EXPORT-REPAIR`, а не существующей гарантией. `tempfile::persist` не синхронизирует содержимое и родительский каталог автоматически. Порядок sync, publication journal/manifest/cache и cleanup проверяется для поддерживаемых Windows/Linux filesystems; наличие rename само по себе не доказывает power-loss durability. [NamedTempFile API](https://docs.rs/tempfile/3.27.0/tempfile/struct.NamedTempFile.html).

Свои exporter instances координируются одним vault lock на всё recovery/publication: стандартный `File::try_lock` на постоянном служебном lock file, Busy при занятом vault; файл не заменяется и не удаляется между запусками. Lock не заставляет произвольный внешний editor соблюдать протокол. Hash-check + rename не является compare-and-swap: проверка замечает наблюдаемую правку, но не гарантирует обнаружение каждой гонки внешнего writer между проверкой и заменой. Не обещается ни общий vault commit, ни защита от несогласованного редактора. [File locking](https://doc.rust-lang.org/std/fs/struct.File.html#method.try_lock).

Failure fixtures прерывают запуск до/после intent, между страницами, после manifest до cache и во время cleanup; включают новый target, owned replacement, full с зафиксированной ручной правкой, повторную внешнюю правку, отсутствующий staging и два exporter процесса. Отдельно проверяются новый full job с unchanged страницами и recovery уже опубликованного full intent: первый выполняет предусмотренные записи, второй не повторяет их и не приписывает текущему запуску неисполненные writes. Успешный retry заканчивается тем же желаемым содержимым без лишнего overwrite, конфликт сохраняет пользовательский файл и материалы recovery.

## 13. Сборка приложения и поставка

Clap разбирает root command: no args/`serve` — MCP; `export-obsidian` — экспорт и exit; help/version/errors соответствуют единому CLI baseline с согласованными corrections. `enum Command` и один `match` в composition root выбирают application operation. Не создаётся второй indexer/exporter для CLI. [CLI baseline](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/blob/85296773d02bd1dd9ac0df482e27b785be55faa1/src/cli/commands.ts).

Config читается один раз, зависимости создаются явными конструкторами, startup failure закрывает уже созданные ресурсы. `buildinfo` объединяет app version, Git revision и сведения о сборке; tool features берутся из registry. App version, schema, extraction format, Trust revision и SQLite version не подменяют друг друга.

Готовый React/Vite bundle и SQL migrations встраиваются `include_dir`; Askama уже компилирует шаблоны, дублировать их raw files без runtime-потребности не нужно. MIME, SPA fallback, cache headers и API 404 проверяются. Bun/Node остаётся допустимой build dependency frontend, но Rust backend не запускает Bun для обработки инструментов. Build release фиксирует toolchain, lockfile, features и UI assets; `trust-platform` не включается в Cargo workspace приложения.

`tracing` пишет в stderr. MCP stdout содержит только протокол; CLI machine output сохраняет собственный формат. Сигнал, EOF или transport shutdown запускают явное завершение приложения с отдельным cleanup deadline. Никакой service не вызывает `process::exit` до owner shutdown.

Bundled SQLite требует C build toolchain; это не предположение о чисто Rust binary без native dependencies. Windows/Linux artifacts проверяются на фактическую переносимость, внешние DLL/libc и наличие UI. Размер executable, ZIP, память и время измеряются на одинаковых платформах и сценариях относительно baseline. Сам язык не является доказательством выигрыша.

## 14. Приёмка, исправления и отдельный backlog

Обязательные D-исправления не теряются между «паритетом» и «когда-нибудь»: исправление ignored search flags, потерянных snake_case/camelCase fields в state-machine projection, отсутствующих страниц экспорта и других зарегистрированных дефектов имеет отдельный ожидаемый результат и входит в release gates матрицы. Сравнение различает unchanged contracts и исправленные контракты; ни одну разницу не списывают автоматически на особенности Rust.

При этом остаются явно ограниченные возможности предметной модели:

| Ограничение | Что нельзя обещать при смене языка |
|---|---|
| No-op scan/read/hash | Весь запуск ещё не имеет стоимости `O(Δ)` |
| Frontier по именам/ID/ссылкам | Signature edit не гарантирует semantic diagnostics всех неизменённых callers |
| Analyzer binary по тому же пути без fingerprint | Замена LSP не всегда автоматически инвалидирует прежние facts |
| Versionless diagnostics | Нет доказательства свежести по одной URI при reopen |
| Lexical visibility of bare names | D-SCOPED-IDENTITY устраняет коллизии поддерживаемых nested IDs; разрешение уникальных bare names ещё не доказывает полную IEC visibility |
| `USES_TYPE` из variable declarations | Это не все зависимости return types и struct fields |
| State-machine/data-flow projections | Кандидаты, шаблоны и связи по объявленным inputs/outputs не являются формальным анализом переходов/присваиваний ST |
| Stale source cache pinned Trust | Retirement после delete сохраняется до доказанного upstream исправления |

Эти пункты — отдельный backlog возможностей/модели, а не разрешение потерять имеющуюся функцию. Для graph/query semantics сохраняются уже исправленные minimum depth, ancestor direction и dedup. Для known defects из D-register исправление обязательно; смешивать их с долгосрочным semantic backlog нельзя.

Архитектура принимается доказательствами: внешние fixtures всех поверхностей; DB migrations/rollback и fresh-versus-incremental; overlapping bidirectional RPC IDs; cancellation/commit race; bounded queues и malformed frames; process/thread join; Windows/Linux real-LSP rename/delete; export recovery; React browser suite; одинаковые performance scenarios без неподтверждённых ratios. Отдельно проверяются partial startup failure и повторный concurrent shutdown. Публикация этого плана не означает прохождение этих проверок.

Критерий лаконичности — один путь выполнения каждой операции и один владелец каждого ресурса: общий application API, единый mutation coordinator, один DB transaction boundary, один LSP lifecycle и typed page models. Новая абстракция оправдана конкретным инвариантом или реальной заменяемостью; уменьшение количества строк само по себе не оправдывает скрытую семантику.
