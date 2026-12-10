# R1: выбранные контракты исправлений

Дата: 7 декабря 2026 года. Редакция контракта: `rust-v1`.

Этот документ закрывает выбор поведения D-* для дальнейшей реализации. Он не объявляет новые инструменты, экспорт или telemetry работающими в первом Rust-срезе. Реализованный интерфейс по-прежнему определяется registry; состояние проверок — [отчётом R1](RUST-R1-IMPLEMENTATION.md). Прежние наблюдения хранятся отдельно в [policy-baseline.json](../test/fixtures/rust-migration/policy-baseline.json), целевые примеры — в [target-contracts.json](../test/fixtures/rust-migration/target-contracts.json).

`rust-v1` — редакция согласованного внешнего поведения Rust-поставки, а не новая версия MCP. При переносе затронутых операций в R4 `get_version` получает дополнительное поле `contractVersion: "rust-v1"`, а описания и опубликованные schemas этих операций обновляются вместе с реализацией. До этого четыре работающих инструмента продолжают воспроизводить записанный wire. Ошибки, не затронутые явной дельтой, сохраняют прежний envelope. Числовые JSON-формы `1`, `1.0`, `1e0` означают одно целое значение.

## 1. D-SEARCH-FLAGS

| useRegex | caseSensitive | Совпадение query с именем |
|---|---|---|
| false | false | Прежний SQLite LIKE с branch-specific подготовкой pattern: ASCII case-insensitive, прежняя SQLite Unicode-семантика; `%` и `_` остаются wildcards. |
| false | true | Та же подготовка LIKE-pattern и семантика `%`/`_`, с чувствительным сравнением Unicode scalar values. `_` означает один scalar, `%` — любую последовательность, включая пустую. Backslash не вводит новое escaping. |
| true | false | Rust `regex`, Unicode case-insensitive; ищется совпадение выражения, автоматические `%`/`.*` не добавляются. |
| true | true | Rust `regex`, case-sensitive. Inline flags действуют по правилам самого regex. |

Подготовка LIKE-pattern сохраняет различие веток: **basic** использует query без обёртки, если в нём уже есть `%` или `_`; иначе добавляет `%` с обеих сторон. Поэтому basic query `_` совпадает ровно с одним scalar, а `FB_%` задаёт начало имени. **Advanced и resolve fallback** всегда оборачивают непустой query в `%…%`; пустой advanced query отключает этот фильтр.

Case-sensitive LIKE и regex распространяются на поля имён, по которым ищет соответствующая ветка: basic — POU/TYPE/FIELD; advanced — имя POU или переменной. `direction`, `pouType`, `varType` сохраняют свои прежние правила сравнения; flags не превращают весь SQL-запрос в другую collation. Фильтры `type`/`pouType`/`direction`/`varType` применяются до ограничения выдачи; порядок семейств POU → TYPE → FIELD сохраняется. Исправление поздней фильтрации входит в эту дельту.

`mode=resolve` сначала проверяет точное binary-имя отдельно в каждом допустимом семействе. Если точных строк этого семейства нет, применяется выбранный matcher. Regex валидируется до поиска, даже если точное имя существует. Таким образом сохраняется приоритет точного разрешения и появляется работающий режим fallback. Порядок семейств/строк и формат resolve-ответа сохраняются.

Пустой query в LIKE соответствует всем допустимым именам; пустой regex имеет обычную семантику Rust regex. Для обоих LIKE-режимов сохраняется native предел подготовленного pattern 50 000 UTF-8 bytes, включая добавленные `%`; его превышение является ошибкой, а не пустым результатом. Для regex: максимум 65 536 UTF-8 bytes исходного pattern, compiled size limit 8 MiB, DFA cache limit 2 MiB. Неподдерживаемые lookaround/backreference, invalid pattern и превышение бюджета дают tool validation error, без fallback. При постраничной обработке кандидатов отмена проверяется между ограниченными порциями; лимит результата не используется как лимит кандидатов до фильтрации. Это контракт R2/R4, а не существующий search handler первого среза.

## 2. D-INPUT и D-PAGINATION

Все изменяемые числовые поля принимают конечные целые значения в указанных пределах, без строкового coercion. Верхняя общая граница — `9007199254740991`, чтобы не придавать новому интерфейсу точность, которой не было у JavaScript Number. `null`, строки и boolean остаются ошибками прежнего типа. Missing использует указанный default. Отрицательный ноль равен нулю.

| Инструмент / поле | Default | Принятый диапазон | Значение 0 |
|---|---:|---|---|
| search.limit | 100 | 0…MAX_SAFE_INTEGER | Сохранена прежняя разница веток: basic — repository defaults 100 POU/100 TYPE/50 FIELD без итогового slice; advanced — без slice; resolve — 10. |
| call_chain.limit | 50 | 0…MAX_SAFE_INTEGER | Без ограничения результата; maxDepth действует. |
| global_vars.limit | 50 | 0…MAX_SAFE_INTEGER | Без slice. |
| impact_analysis.limit | 50 | 0…MAX_SAFE_INTEGER | Без slice для direct и transitive. |
| metrics.limit | 50 | 0…MAX_SAFE_INTEGER | metrics list — без slice; hotspots — 10; запрос одного POU не ограничивается этим полем. |
| get_graph.limit | 100 | **1**…MAX_SAFE_INTEGER | Validation error: прежняя страница `[]` с вечным cursor `0` исправляется. |
| get_entity_source.contextLines | 5 | 0…MAX_SAFE_INTEGER | Только диапазон сущности. Значение сначала ограничивается реальным числом строк перед арифметикой offsets. |
| detect_code_clones.minVariables | 3 | 0…MAX_SAFE_INTEGER | Допускает пустую структурную сигнатуру, без искусственного повышения до 1. |
| batch_index.maxFilesPerBatch | 25 | 1…MAX_SAFE_INTEGER | Ошибка; это размер порции, не число параллельных writers. |
| call_chain.maxDepth | 10 | 1…100 | Ошибка; существующая граница сохраняется. |

Новые numeric range/fraction ошибки имеют issue `{code:"custom", path:[<field>], message:"Expected an integer between <min> and <max>"}` внутри прежнего tool-error envelope. Для уже действовавших ограничений `maxDepth` и нижней границы/целочисленности `maxFilesPerBatch` сохраняются зафиксированные прежние issues; новая верхняя safe-integer граница batch получает указанный custom issue. Integer/minimum/maximum публикуются в schema одновременно с codec. Большое допустимое limit не является разрешением на предварительное выделение такого массива; SQL/итератор ограничивается реальным числом строк и admission/cancellation budget.

`get_graph` возвращает общую страницу POU+TYPE. Фильтр `includeTypes` сохраняет категории `POU`/`TYPE`, пустой массив даёт пустой граф. Total считается по тому же фильтру. Порядок: `name COLLATE BINARY`, затем категория `POU`/`TYPE`, затем существующий stable ID `COLLATE BINARY`. Это явное изменение старого порядка по file/range и двух независимых LIMIT/OFFSET.

Cursor `g1:<offset>` содержит целое десятичное offset 0…MAX_SAFE_INTEGER. Legacy строка из ASCII цифр без префикса принимается как offset **общей** страницы; missing и пустая строка означают 0. Ведущие нули допустимы, вывод нормализуется. Пробелы, знак, дробь, exponent, `12tail`, другой version prefix и overflow отвергаются. Следующий cursor равен `g1:<offset + nodes.length>` только при наличии следующих строк; в конце поле отсутствует. Offset ≥ total возвращает пустые nodes/edges, тот же total и отсутствие nextCursor. Прежний cursor нельзя продолжать через переключение backend: после upgrade клиент начинает обход заново.

Edges сохраняют baseline projection: возвращаются исходящие рёбра показанных nodes, даже если target находится вне страницы. Полный обход без пропусков/дубликатов гарантируется для неизменного graph. На фоне мутаций offset-cursor не объявляется snapshot-consistent.

## 3. D-WORKSPACE и D-URI

Workspace фиксируется при приёме операции и вместе с результатом передаётся presenter. Непустой `directory` выбирает workspace для всех 18 codecs, которые его принимают, включая четыре SQL-graph инструмента. Пустая строка/missing используют captured active workspace; при отсутствии active — cwd. Строка из пробелов является буквальным путём, не неявно пустым значением. Относительный directory разрешается от cwd процесса. Неподдерживаемый/недоступный путь даёт ошибку до открытия use case. Canonical filesystem identity и lexical presentation path хранятся отдельно.

`get_version` не открывает workspace. `reset_graph` и `obsidian_export` используют captured active workspace и не получают скрытый новый directory. Resource read использует active workspace на входе. HTTP action с существующим явным workspace использует его, остальные — captured active. Изменение active после await не меняет ни БД, ни нормализацию пути уже принятого запроса. Для batch capture принадлежит принятой сессии. Последующий status/abort сначала проверяет выбранный directory и ищет сессию только в этом workspace, как прежний workspace-specific BatchIndexer. Он не переносит задание и не меняет active workspace; presenter использует сохранённый workspace сессии.

Legacy URI parser сохраняется по [22 наблюдениям](../test/fixtures/rust-migration/policy-baseline.json): `+` остаётся plus; percent-decode применяется к template path и query values, но не keys; encoded slash входит в имя; повторный query key перезаписывается последним; `a=b=c` даёт значение `b`; дополнительный `?` отсекается; повторные slash отфильтровываются как в baseline. Статический URI с подпутём, например files/list, игнорирует query. `view` имеет приоритет над `v`, если непустой. Не подменять эти правила `URLSearchParams`.

Некорректный percent/UTF-8 в декодируемой части возвращает записанную ошибку `URI malformed` через прежний resource JSON-RPC error mapping. Decoder возвращает Result, без panic и без изменения identity через lossy decoding. В том числе `%ED%A0%80` не становится допустимым scalar. Прежние NUL/encoded-symbol результаты parser остаются parser-данными; файловые операции обязаны отдельно отклонять недопустимый OS path.

## 4. D-FSM-DTO и D-FSM-VIEWS

`state_machine` сохраняет поиск реальных candidates по текущему SQL-признаку; DTO содержит `id`, `pouName`, `pouType`, `filePath`, `startLine`, `endLine`. Передача SQL snake_case как якобы camelCase запрещена. Это candidate discovery, без заявления о найденных состояниях.

Resource `full` возвращает реальный candidate, `analysisLevel:"candidate"`, `states:[]`, `transitions:[]`, `metrics:null` и note `State extraction is not implemented for this candidate`. Пустые массивы вместе с этим discriminator не означают, что в исходнике доказано отсутствие состояний. Остальные пять views возвращают resource content `{error:"State extraction is not implemented for this candidate", uri, view, analysisLevel:"candidate"}`. Шаблонные State1/State2 удаляются. Unknown view получает явную ошибку `Unknown statechart view: <view>`. Отсутствующий candidate сохраняет прежний not-found ответ. Полноценный CASE extractor потребует отдельного подтверждённого расширения модели; он не подменяется рисунком.

## 5. D-CANCEL, D-RUNTIME и D-TELEMETRY

| Момент отмены | Наблюдаемый результат |
|---|---|
| До admission / в очереди до исполнения | Cancelled, без SQL/file/LSP эффекта. |
| В source/LSP/CPU работе | Прервать cooperative stage; не публиковать частичные facts. Blocking OS call имеет собственную границу отменяемости. |
| В транзакции до commit | Полный rollback файла, прежние definitions/refs/hash/diagnostics сохраняются. |
| После успешного commit | Committed; поздний token не превращает успех в отмену и не прерывает следующую job. |
| Потеря receiver принятой SQL job | Владение сохраняется executor: известный commit/rollback, без потерянной транзакции. |
| Cleanup | Отдельный deadline и owned task; уже отменённый request token не отменяет закрытие. |

`server_started` получает `schemaVersion:2` и `runtime:{kind:"rust", version:<rustc>, build:{applicationVersion, revision, target}}`. Поле `bunVersion` в Rust отсутствует. UI принимает v2 и старый event без schemaVersion, у которого runtime выводится из настоящего bunVersion; старые события не переписываются задним числом. Отсутствующая build revision отображается как unknown. Остальные старые fields `id`, `ts`, `kind`, `pid`, `uiPort` сохраняются. `ts` и прежние cache timestamps остаются целыми UTC epoch milliseconds, как Date.now в baseline.

WS envelope сохраняет `type:"events"` и `events`; v2 добавляет `schemaVersion:2` и `streamId` (128-bit OS-random hex, новое значение на запуск процесса). Внутри stream ID монотонны; между процессами ID несопоставимы. Replay v2 передаёт `streamId` вместе с sinceId. При неизвестном/отличающемся streamId сервер сначала выдаёт `{type:"telemetry_reset",schemaVersion:2,streamId,reason:"stream_changed"}`, затем текущий replay; UI сбрасывает cursor и обновляет authoritative snapshot. Legacy replay без streamId получает reset и текущий ring целиком, не фильтруется чужим sinceId. Приняты следующие максимумы: replay **1000 events / 4 MiB**, pending live **256 events / 1 MiB**, очередь клиента **256 events / 1 MiB**, отдельный serialized event **64 KiB**, клиентов **32**, один WS message **1 MiB**. Bytes измеряются по сериализованному UTF-8 payload; сериализация сама ограничена budget, огромный draft не создаёт неограниченную промежуточную строку. Эти пределы входят в acceptance stress tests R4.

Переполнение replay удаляет oldest и хранит диапазон потери. Переполнение pending live удаляет oldest и записывает gap; публикация никогда не ждёт socket. Oversized event отбрасывается с gap reason `event_too_large`. Gap передаётся отдельным control envelope `{type:"telemetry_gap", schemaVersion:2, streamId, firstDroppedId, lastDroppedId, reason, oldestAvailableId, newestAvailableId}`; счётчики gap занимают фиксированное место, не рекурсивно публикуются как обычные events. Slow client закрывается с WS code 1013/reason `telemetry_backpressure`; reconnect/replay сначала получает gap, если sinceId уже вне доступного диапазона. Пересылка replay также соблюдает message/client budgets. HTTP/session result остаётся доступным независимо от доставки событий.

## 6. D-EXPORT-REPAIR, D-EXPORT-ATOMIC, D-EXPORT-NAMES, D-EXPORT-SNAPSHOT

Приняты ранее заданные journal/recovery правила. Для каждого ограниченного publication batch сохраняются typed intent, staged bytes, expected-before (`Absent` либо hash) и target hash. Recovery исполняется до нового render. Current=desired означает уже исполненную публикацию; current=expected допускает следующий шаг; неожиданные отсутствие/изменение или потеря нужного staging дают conflict. Новый path создаётся no-clobber. Existing target не удаляется перед заменой. Manifest публикуется последним authoritative checkpoint, затем совместимый cache; intent удаляется после обоих. Процессуальная crash recovery проверяется на обеих ОС; hash+rename не выдаётся за CAS с внешним editor или гарантию при произвольной потере питания.

Incremental: отсутствующая известная generated page восстанавливается; ручное изменение существующей страницы вызывает conflict. Full может заменить известную принадлежащую exporter страницу, записав её текущий observed hash до публикации. Ни basename, ни совпавший rendered hash не доказывают ownership. Legacy vault без manifest не принимается автоматически: операция возвращает конфликт ownership с перечислением затронутых путей; перенос собственности требует отдельного явно выполненного migration workflow. Неподтверждённые страницы не удаляются.

Manifest format v1 хранит mapping entity identity → relative page path → last published hash. Frontmatter format v2 содержит все прежние поля; строковые YAML values и tags сериализуются как JSON-quoted strings. Обычные уникальные переносимые имена сохраняют `pous/<name>.md` / `types/<name>.md`. Безопасный набор basename — ASCII letters/digits/underscore/dot/hyphen; каждый иной UTF-8 byte кодируется `%HH`, включая `%`. Пустое имя, `.`/`..`, Windows reserved basenames (ASCII case-insensitive часть до первой точки: CON/PRN/AUX/NUL/COM1…9/LPT1…9) и trailing dot запрещены как bare filename. При case-insensitive коллизии basename среди всех сущностей, reserved/пустом/точечном имени, trailing dot или превышении 200 ASCII bytes применяется `<prefix>~<sha256(kind + NUL + stableId)>`, где prefix ограничен 120 bytes без разрыва `%HH`; suffix — полные 64 hex. Итоговый mapping снова проверяется на collision, не выбирается по порядку обхода. Для reserved/пустого/точечного basename prefix начинается с `entity_`; trailing dot перед suffix удаляется. Непредставимые alias-символы не вставляются в wiki syntax: для таких имён используется обычная Markdown-ссылка с escaped label и percent-encoded relative path.

После первого publish mapping закреплён manifest: появление новой сущности не переименовывает существующую страницу. Новая коллизия получает suffix, для незанятого ordinary name сохраняется bare имя. Все YAML/index/cache/wikilinks используют один mapping. Bare `[[name]]` сохраняется только для уникального обычного имени; остальные ссылки содержат relative page path и безопасно экранированный display name. Нельзя делать slug только для links при ином filename. Определение ownership и проверка конфликтов происходят до изменения целевых файлов.

Export получает один согласованный owned DB snapshot для всей операции и освобождает read transaction перед rendering/publication. Ограниченные batch относятся к файловой публикации, а не к смене DB revision. Export проверяет hash source против индексного hash. Весь render получает один immutable SourceSnapshot. Source mismatch → конфликт, без render по смешанным редакциям. Изменение файла после чтения не меняет уже captured snapshot; обещание относится к индексной редакции, а не к последним bytes на диске в момент rename. Recovery использует прежние staged bytes, не новый исходник. `get_entity_source` сохраняет documented current-source режим и не получает скрытой гарантии индексного snapshot.

## 7. D-IDENTITY, D-SEMANTIC и границы transport

При переносе языка сохранялись baseline IDs, extraction version и доступные scope facts. Последующее исправление #12 вводит явный [D-SCOPED-IDENTITY](ISSUE-12-SCOPED-IDENTITY.md): nested IDs с владельцем, extraction format 2, same-hash reindex и адресный relink; top-level IDs и SQLite schema v5 сохраняются. Сохраняются обязательный restart Trust после удаления, durable references и адресный relink. Не обещается semantic invalidation всех callers после изменения signature/type/LSP build. Более сильная гарантия требует отдельной версии и real-Trust fixtures.

`D-MCP-FRAME-LIMIT`: входная строка MCP ограничена 16 MiB raw bytes без LF, с учётом CR. Дополнительно сохраняется recursion budget закреплённого serde_json — 128 уровней parser (включая внешний envelope); предел вложенности проверяется corpus. Oversized frame отбрасывается до следующего LF, после чего принимаются следующие сообщения; rejected frame не вызывает JSON-RPC reply. Это намеренная дельта к неограниченному Bun transport. Malformed JSON/envelope, BOM и UTF-8 поведение фиксируются отдельным [framing corpus](../test/fixtures/rust-migration/mcp-framing.json).

`D-MCP-SCALAR`: escaped lone UTF-16 surrogate в JSON не превращается в другое имя через replacement. Frame отвергается, следующий валидный запрос обрабатывается. Это явная дельта к JS strings, сохраняющим непарные surrogate; обычные surrogate pairs и lossy UTF-8 transport decoding имеют отдельные fixtures. Числовые RPC IDs/progress tokens сохраняют safe-integer границы baseline SDK и эквивалентные integer JSON-формы.

D-MCP-SCALAR также фиксирует конечный числовой диапазон JSON parser: raw `1e309`/`-1e309` в arguments отбрасываются как непредставимые scalar, хотя Bun превращает их в Infinity и возвращает tool validation error. Это отдельное ограничение от safe-integer диапазона RPC IDs: конечное `9007199254740992` в произвольном argument не отбрасывается transport и проходит к обычной проверке типа. Все три случая записаны в framing corpus.

Остановка stdio — отдельный lifecycle contract: signal должен закрыть процесс при открытом клиентском stdin после остановки listener/workspaces/DB и принадлежащих I/O потоков. Завершение с подтверждённым cleanup и ошибка неподтверждённого OS cleanup различаются; timeout не переименовывается в успешное закрытие.

## 8. Уточнения полного Rust-продукта

### D-METADATA и D-PUBLIC-ID

Каталог сохраняет 21 прежнее имя инструмента и JSON в `content[].text`. Описания — короткие директивы; общие правила выполнения находятся один раз в MCP `instructions`. `directory` опубликован у 18 инструментов, которые его поддерживают. Повторяющийся необязательный `$schema` не передаётся в каждом input schema. `outputSchema` не добавляется: автоматическая распаковка результата некоторыми code-mode клиентами изменила бы прежнюю форму ответа. Обязательные типы, defaults, enum и ограничения чисел остаются в schema и codec. Полный каталог хранится в `crates/stgraph-app/src/mcp/catalog.json`, измерение — в `docs/evidence/rust-complete/mcp-metadata.json`.

`get_graph`, `list_file_entities` и `state_machine` сохраняют публичные ID сущностей: рёбра можно соединить с узлами и использовать stable identity. Остальные компактные проекции сохраняют прежнее удаление внутренних ID. Относительный `filePath`, возвращённый запросом, принимается `list_file_entities` относительно захваченного workspace. Физический canonical path служит ключом владельца; сохранённый logical path и request logical path не заменяются Windows verbatim prefix или symlink target в wire presentation.

### D-EXPORT-ORDER и D-EXPORT-COMPLETE

Индекс vault сортируется детерминированно по UTF-16, вместо зависимого от платформы/locale JavaScript `localeCompare`. TYPE Used By использует настоящие `USES_TYPE`; индекс включает также POU категорий, не попавших в PROGRAM/FUNCTION_BLOCK/FUNCTION/METHOD. Это явные исправления полноты и воспроизводимости экспорта. Страницы и ссылки проверяются byte golden fixtures с отдельными ожидаемыми поправками формата v2.

### D-SOURCE-LIMIT

Индексирование, `get_entity_source` и экспорт ограничивают один исходный файл **4 MiB raw bytes**. Ровно 4 MiB допускаются; следующий byte вызывает явную ошибку, а не усечение. Чтение проверяет лимит по полученным bytes, включая рост файла после `stat`. Для индексирования сохраняются предыдущие definitions, references, hash, timestamps и diagnostics; только `index_version` неудачного файла становится 0 (dirty), чтобы повторная попытка не была пропущена. `get_entity_source` сообщает ошибку чтения. Экспорт прекращается до публикации новых страниц с `Export resource limit`; прежние файлы vault сохраняются. Ограничение относится к исходному файлу, а не только запрошенному диапазону строк.

Дополнительные пределы: scan — 100 000 файлов, semantic call sites — 250 000 на файл; экспорт — 256 MiB для captured sources вместе с индексом строк, 128 MiB manifest, publication batch — 64 записи / 16 MiB. Превышение даёт ошибку до успешной публикации соответствующей операции. Эти budgets ограничивают накопление данных; они не являются обещанием фиксированной задержки произвольного LSP/SQL/OS вызова. External `verify-rust-product.py` проверяет границу source, ошибки трёх инструментов и неизменность всех persisted facts при отказе.

### D-LSP-DEFAULT: комплектный анализатор

Приоритет: непустой explicit `lspPath` → непустой `TRUST_LSP_PATH` → сохранённый `st_meta.lspPath` → существующий файл `trust-lsp[.exe]` рядом с executable приложения → прежнее bare имя в `PATH`. Новый sibling-default позволяет распакованному комплекту работать из независимого ST workspace. Несуществующий явно выбранный путь остаётся ошибкой настройки; автоматической подмены нет. Пустое значение пропускается, каталог не считается executable. Проверки: resolver unit tests и индексация извлечённого архива с пустым runtime PATH и без TRUST_LSP_PATH.

### D-LSP-TIMEOUT-RETIRE: остановка анализатора после таймаута

Истечение deadline запроса или получение уже просроченного ответа делает LSP-сессию непригодной для повторного использования. После очистки текущего документа индексатор выполняет ограниченный по времени shutdown; не отвечающий процесс принудительно завершается с ожиданием его выхода до запуска следующего анализатора. Последующие файлы batch обрабатываются новым процессом. `$/cancelRequest` остаётся уведомлением об отмене, а не подтверждением остановки вычисления.

Та же остановка обязательна после исчерпания ожидания стабильных символов (`NotReady`) или актуальной push-диагностики (`DiagnosticsMissing`), даже если отдельные запросы завершались вовремя. Pull-запрос диагностики для подтверждения пустого outline использует меньший из собственного deadline и оставшегося общего deadline готовности; он не начинает новый независимый бюджет. Подтверждённый пустой outline с актуальной диагностикой остаётся допустимым результатом и не требует перезапуска процесса.

Ранее опубликованный снимок неудачного файла сохраняется, `index_version = 0` оставляет файл доступным для повторной индексации. Обычная пользовательская отмена запроса не приравнивается к таймауту. Cleanup имеет отдельные deadlines, поэтому время всей операции может превышать бюджет готовности. Форматы ошибок, SQLite schema v5 и extraction format 2 сохраняются. Регрессионные проверки используют не отвечающий дочерний процесс без расходования памяти, незавершённое ожидание готовности и отсутствующую/устаревшую диагностику; отдельно проверяются [фрагменты CODESYS и исходники без заголовка POU](CODESYS-PARSER-RECOVERY.md) настоящим закреплённым Trust.

### D-TELEMETRY: завершение соединений

Штатная остановка сервера завершает WebSocket кодом `1001`, reason `server_shutdown`; slow-client/backpressure сохраняет `1013`, reason `telemetry_backpressure`. Lifetime регистрируется до передачи upgrade в Axum; shutdown закрывает admission, сигнализирует сокетам и ожидает все зарегистрированные lifetime, включая ещё не завершённый upgrade. Timeout возвращается как ошибка cleanup.

### D-DASHBOARD-CANVAS: общий native/WASM интерфейс

Dashboard перенесён с React DOM на общий Rust `egui/eframe` canvas для браузера и desktop. MCP/HTTP/телеметрия, активная рабочая область, значения графа, подтверждение очистки и порядок событий сохраняются. Меняется модель представления: вместо DOM/Radix используется focus/modal egui, в native включён AccessKit, в web предусмотрены явные screen-reader announcements. Старые DOM axe-результаты не устанавливают доступность нового canvas. Временные метки отображаются в UTC одинаково на обеих платформах; поиск, JSON export и копирование выполняются средствами интерфейса. Подробная матрица функций и ограничения: [UI Rust migration](UI-RUST-MIGRATION.md).

### D-DASHBOARD-FORCE: свободная двумерная раскладка графа

Глубина обхода и тип POU больше не задают строку или столбец. Раскладка использует
адаптированный Rust-движок [Speed Graph](GRAPH-ENGINE.md): круглые узлы, силы
притяжения/отталкивания, затухание движения и перетаскивание. Рёбра изображаются
прямыми связями или дугой для self-loop; направление выделенных связей показано
стрелками. Подписи зависят от масштаба, наведения и выбора. Публичные ID, порядок
сущностей, направленные и повторные отношения сохраняются в данных и инспекторе;
объединение пар для физических пружин не удаляет отношения.

Фильтры меняют видимость, сохраняя физику полного графа. Обновление того же
workspace сохраняет координаты по ID, камеру и выбор; смена workspace или endpoint
сбрасывает состояние раскладки. После затухания граф прекращает запрашивать кадры
анимации. Изменение представления намеренное: геометрия прежнего прямоугольного
renderer не является oracle для нового. Проверяются точные данные и повторяемость
геометрии внутри каждой реализации; [регрессии и снимки интерфейса](GRAPH-VALIDATION.md)
подтверждают новый контракт. [Замеры CPU и аллокаций](GRAPH-PERFORMANCE.md)
сопоставляют эти разные представления без утверждения визуальной эквивалентности.
