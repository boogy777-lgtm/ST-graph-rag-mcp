# R1: наблюдаемые контракты и решения по совместимости

Дата: 7 декабря 2026 года. **Статус: R1 выполняется; этот документ не закрывает R1 или функциональную матрицу.**

Реестр требований остаётся в [RUST-PARITY-MATRIX.md](RUST-PARITY-MATRIX.md). Здесь записаны проверенные наблюдения первого corpus и конкретные решения для review. «Контракт выбран» и «функция реализована/проверена» — разные состояния. Полный интерфейс, индексирование, экспорт и переключение поставки остаются в R2–R6 согласно [основному плану](RUST-MIGRATION-PLAN.md).

## 1. Источник фактов и граница первого среза

Baseline — `85296773d02bd1dd9ac0df482e27b785be55faa1`; начальная рабочая ревизия — `dafa822`, уже содержащая Rust-план. Команда `git diff 85296773d02bd1dd9ac0df482e27b785be55faa1 dafa822 -- src package.json bun.lock` не обнаружила различий. Точные полные SHA, версия Bun, платформа, hashes прочитанных исходников и результат повторного сравнения находятся в [provenance.json](../test/fixtures/rust-migration/provenance.json).

Corpus получен запуском настоящего `src/index.ts` через Bun, обменом JSON-RPC по stdin/stdout и завершением через EOF. Это запуск исходного сервера; результат не выдаётся за проверку старого standalone executable или за Windows-проверку. Источник схем принимаемых аргументов — реально вызванный Zod `safeParse`, а не вручную переписанный JSON Schema.

Первый Rust-срез предназначен для реального чтения существующей БД, проверки транзакции reset и прохождения транспортного пути. Он содержит только реализованные операции. Неперенесённые инструменты не объявляются готовыми посредством регистрации или успешного пустого результата. Проверка возможности `rmcp` передать legacy `resourceTemplates` проводится отдельно от списка реально реализованных ресурсов среза. Полный список двух статических и трёх шаблонных ресурсов обязателен к R4/R5.

## 2. Что уже записано в corpus

| Файл | Проверяемый материал |
|---|---|
| [seed.json](../test/fixtures/rust-migration/seed.json) | Четыре исходных файла, три POU, один TYPE, три переменные, четыре ребра, symbolic references и диагностика. Цикл `FB_Pump → FC_Helper → FB_Pump` намеренный. |
| [database-v5.json](../test/fixtures/rust-migration/database-v5.json) | Реальная схема SQLite из `sqlite_master`, meta и все значимые строки seeded БД до reset; hash исходников вычислен SHA-256. |
| [tools-list.json](../test/fixtures/rust-migration/tools-list.json) | Фактические опубликованные имена, descriptions, schemas и порядок всех 21 tool. |
| [accepted-codecs.json](../test/fixtures/rust-migration/accepted-codecs.json) | Все 21 экспортированных codec: defaults, missing/null, unknown fields, скрытый `directory`, необязательные поля и числовые границы. |
| [resources-list.json](../test/fixtures/rust-migration/resources-list.json) | Фактический результат с двумя resources и тремя resourceTemplates в одном объекте. |
| [protocol.json](../test/fixtures/rust-migration/protocol.json) | Запросы/ответы 18 существующих tools, неизвестного tool/method, resource reads, шести statechart views, ошибочных аргументов и reset. |
| [wire.jsonl](../test/fixtures/rust-migration/wire.jsonl) | Строки фактического wire, включая double-encoded JSON в `content[].text`; имя session находится снаружи сохранённой строки. |
| [negotiation.json](../test/fixtures/rust-migration/negotiation.json) | Отдельные процессы для старого `2024-10-07` и неподдерживаемого `1900-01-01`; обычный `2024-11-05` сохранён в основном protocol corpus. |
| [cli.json](../test/fixtures/rust-migration/cli.json) | Тексты, stdout/stderr и exit codes help/version/errors, включая приоритет help после лишнего аргумента и после `--`. |

Нормализуется только точный временный префикс workspace в `$WORKSPACE`. Сохраняются ID, порядок массивов, отсутствующие поля, null, текст ошибок и внутренние JSON-строки. Seed создан через baseline SQLite schema и явную транзакцию; он доказывает ожидаемый query/reset contract, **но не извлечение данных настоящим Trust LSP**. `index`, `batch_index` и `obsidian_export` имеют schema/codec fixtures, но не заявлены выполненными wire-сценариями этого corpus.

Повторная запись corpus:

```bash
bun install --frozen-lockfile
bun scripts/capture-rust-baseline.ts
```

Запуск создаёт изолированный временный workspace, поднимает baseline dashboard, выполняет запросы и удаляет временные данные после завершения. Пользовательская БД не используется. Если baseline Git object отсутствует, provenance честно помечает сравнение исходников как неустановленное; это нельзя считать доказанным запуском закреплённой ревизии.

## 3. Наблюдения, влияющие на адаптер MCP

1. `initialize` сохраняет `serverInfo.name = st-only-mcp-server` и capabilities `tools:{}, resources:{}`. Протокольная версия — не версия приложения; результаты negotiation находятся в corpus.
2. `get_version` игнорирует содержимое допустимого объекта arguments. Переданный `arguments:null`, массив или строка отклоняется транспортным SDK раньше handler. Не следует превращать JSON null в отсутствие arguments через обычный `Option<T>`.
3. Отсутствие `arguments` и `{}` различаются там, где handler сам вызывает `parse`. В частности, отсутствие arguments у `reset_graph` — ошибка object codec, а `{}` выбирает `force=false`.
4. Неверный **outer** `params` имеет другой путь ошибки. В наблюдаемом baseline для строки/массива не получено stdout-ответа в течение 1 секунды; следующий корректный запрос успешно обработан. Corpus хранит `observation`, а не выдуманный JSON-RPC error. Отдельная проба строки также достигала 15-секундного deadline без ответа. Это не обещание бесконечного молчания и не принятие молчания как желательного исправленного поведения Rust.
5. Zod-ошибка handler возвращается как `{success:false,error:<строка>}` внутри `content[].text` с `isError:true`. Ошибка transport codec имеет JSON-RPC error envelope. Бизнес-ответ `reset_graph(force=false)` содержит `success:false`, но `isError` отсутствует.
6. `resources/list` фактически передаёт нестандартное `resourceTemplates`. Потеря этого поля обычным SDK DTO не является совместимым переносом. Нужен предусмотренный архитектурой типизированный транспортный адаптер.
7. Ресурсы сохраняют ID и абсолютные пути; tool presentation удаляет некоторые вложенные поля и делает пути относительными. Например, `st://calls/FB_Pump` содержит ID caller/callee; tool `call_hierarchy` возвращает только file/line. Объединять эти DTO нельзя.
8. `getSQLiteManager` создаёт БД при первом чтении. Отсутствие LSP не мешает чтению. «Новый workspace» не тождественен ветке `not_indexed`: fixture и сервис должны различать эти состояния.
9. State-machine baseline действительно теряет поля: seeded запрос вернул два пустых candidate objects. В ветви DOT вследствие этого получается ошибка `pouName.replace`. Это наблюдение усиливает D-FSM-DTO; такой ответ не становится целевой нормой.

Существующие ошибки SDK/Zod не следует получать случайно из нового crate. Первоначальный совместимый адаптер сохраняет проверенные envelope и argument-presence distinctions. Если текст/код на malformed outer envelope меняется, это фиксируется отдельной строкой ожидаемой дельты до объявления полной совместимости.

## 4. Решения по D-* для review

В колонке состояния «планом принято» означает, что правило уже задано основным планом. «Предлагается» означает конкретный выбор для проверки основным исполнителем; сам этот документ не объявляет соответствующую реализацию готовой.

| ID | Решение | Состояние / необходимое доказательство |
|---|---|---|
| D-SEARCH-FLAGS | Сохранить default SQLite LIKE. Case-sensitive literal mode сохраняет `%`/`_` как wildcards, но сравнивает чувствительно к регистру. Regex mode использует опубликованный Rust regex syntax, ограниченный pattern/compiled budget, без fallback при ошибке. Фильтры применяются до limit. | Планом принято; четыре сочетания flags, Unicode, wildcards, invalid regex, resolve и pagination fixtures ещё нужны. |
| D-FSM-DTO | Передавать реальные identity/type/file/range полями DTO. Сохранить честную семантику «кандидат POU», пока CASE-анализ не реализован. | Планом принято; baseline дефект воспроизведён. Целевой DTO fixture и Rust mapping остаются открыты. |
| D-FSM-VIEWS | При отсутствии модели состояний возвращать явную ошибку `State extraction is not implemented for this candidate` для flat/tree/transitions/dot/mermaid; full возвращает реальный candidate и явное `analysisLevel: "candidate"`, без выдуманных State1/State2. Окончательная schema/версия должна быть зафиксирована до R4. | Предлагается; новые ожидаемые ответы ещё не являются принятым или реализованным интерфейсом. |
| D-WORKSPACE | Зафиксировать workspace в начале запроса и передавать его через use case и presentation. Непустой скрытый `directory` выбирает workspace для всех tools, чьи legacy codecs его принимают, включая SQL-graph. Missing/пустой directory использует captured active workspace; при отсутствии active — cwd. Resource/HTTP action используют captured active workspace; get_version workspace не открывает. Reset/obsidian не получают новый directory без изменения codec. | Предлагается; нужен concurrency fixture A/B и независимая проверка канонизации/непустого path. |
| D-PAGINATION | `get_graph` возвращает одну общую страницу POU+TYPE с total по тому же filter. Порядок: binary name, entity kind, stable id. Новый opaque cursor `g1:<offset>`; legacy decimal cursor принимается только как целое неотрицательное смещение общей страницы. Иные строки — явная validation error. Гарантия полного обхода относится к неизменяющемуся graph snapshot; обход на фоне мутаций не выдаётся за consistent snapshot. | Предлагается; breaking delta per-kind → merged-page требует опубликованной версии/fixtures, tie cases и полного прохода без потерь/дубликатов. В первом срезе не реализуется. |
| D-INPUT | На первом срезе сохранить missing/null/unknown distinctions существующих codecs. Не вводить blanket integer conversion. Для переноса query limits отдельно принять схему целых `0..MAX_SAFE_INTEGER`, а context/minVariables — целых неотрицательных; defaults и существующие zero-семантики сохранять отдельно для каждой операции. Negative/fraction/overflow должны иметь именованную validation delta, а не panic. | Частично предлагается; numeric changes намеренно не считаются принятыми до таблицы old/new с последствиями для каждого tool. Schema corpus уже показывает исходно принимаемые значения. |
| D-URI | Сохранить legacy decoding: `+` остаётся plus, encoded separator декодируется в имени, повторный key использует последнее значение. Malformed percent не должен panic. В первоначальном compatibility adapter сохранить наблюдаемый error envelope; переход на стандартное URL query decoding не выполнять. | Предлагается; `%FF`, encoded underscore, plus уже записаны, repeated query keys/encoded `=` требуют расширения corpus до R4. |
| D-CANCEL | Каждая job имеет собственный token; при cancellation до commit — rollback, после commit — committed. Dropped receiver не отменяет принятую SQL job сам по себе. Progress hook текущей job снимается на любом выходе до следующей job. Cleanup имеет собственный deadline. | Планом принято; queued/active/cancel–commit race/next-job и dropped receiver проверки нужны отдельно. Нет заявления о полном R3 cancellation. |
| D-RUNTIME | Versioned telemetry payload содержит `runtime: {kind:"rust", version:<rustc>, ...buildInfo}`; для legacy UI consumer допускается чтение старого bunVersion, но Rust никогда не заполняет bunVersion своей версией. | Направление принято планом; конкретная event version и совместимый UI reader ещё не закрыты. |
| D-TELEMETRY | Ограничить count и bytes replay/live/client очередей; lagging client получает observable gap/reconnect policy. Network backpressure не удерживает mutation owner. Итог задания хранится workspace/session независимо от доставки telemetry. | Планом принято; конкретные budgets и stress fixtures остаются частью R1/R4, HTTP asset сам их не доказывает. |
| D-EXPORT-REPAIR | Missing известной generated page восстанавливается. Incremental mismatch существующей страницы → conflict. Full может заменить известную принадлежащую exporter страницу с предварительно записанным expected current hash. Чужое имя файла не доказывает ownership. | Планом принято; first slice не переносит exporter. |
| D-EXPORT-ATOMIC | Typed persisted intent, staged bytes, recovery до нового render. Manifest публикуется последним authoritative checkpoint; затем legacy cache; journal удаляется после обоих. Expected-before mismatch, потеря staging и необъяснённое отсутствие страницы дают conflict. Без delete-before-replace, без обещания CAS с внешним редактором. | Планом принято; Windows/Linux process-crash/recovery fixtures остаются открыты. |
| D-EXPORT-NAMES | Сохранить существующий filename для обычного уникального имени. Коллизии names/case/Unicode должны разрешаться стабильным suffix из entity identity с единым mapping для YAML/wikilinks/index/cache. Legacy vault без ownership manifest не принимается автоматически за принадлежащий exporter. | Предлагается; точный suffix/escaping/ownership migration требует отдельной format fixture до R4. |
| D-EXPORT-SNAPSHOT | Для каждой страницы сравнить hash прочитанного source с зафиксированным индексным hash; mismatch → явный source-revision conflict. Не смешивать свежий source со старым graph и не называть его согласованным снимком. `get_entity_source` до отдельного versioned изменения сохраняет documented current-source режим. | Предлагается; fixture source edit между query/read/render/commit нужен до R5. |
| D-IDENTITY | В R1–R4 сохранять baseline ID, extraction version и доступные scope facts. Qualified-identity redesign не вводить в эту миграцию скрытно; он требует отдельного versioned DB/cache/link перехода. | Предлагается как граница scope; seed ID здесь искусственные и не доказывают LSP-generated identity parity. |
| D-SEMANTIC | Сохранить известные границы анализатора, обязательный restart после удаления и адресный relink. Не объявлять automatic semantic freshness callers после signature/type/LSP-build change. Более сильная гарантия требует dependency/profile invalidation и real Trust fixtures. | Планом принято как claims gate; конкретный index lifecycle переносится в R3. |

Циклы не вводятся как новый `D-CYCLE`: существующий GRAPH-01 уже задаёт bounded traversal и результаты по глубине. Seed фиксирует цикл как проверку сохранения согласованной семантики. Менять recursion на произвольное «уникальное посещение каждого узла» без соответствующей дельты нельзя.

## 5. Что остаётся незакрытым

Этот corpus не покрывает real-LSP startup/frames/version/UTF-16, progress notification с token 0, index/batch cancellation, multi-workspace concurrency, DB v3/v4 migration, crash recovery exporter, HTTP/WS нагрузку или полный UI lifecycle. Проверки этих механизмов должны появиться в своих рабочих компонентах и итоговом R1 evidence. Нет основания переводить все строки матрицы в `verified` по наличию этих JSON-файлов.

Следующая проверка corpus — воспроизвести реализованные запросы на Rust artifact с той же seeded БД, сравнив protocol envelopes и разобрав JSON внутри content отдельно. Fixture со старой ошибкой переносится только при отсутствии принятой D-дельты; обязательные D-FSM/D-SEARCH/D-EXPORT исправления должны иметь отдельные ожидаемые результаты.
