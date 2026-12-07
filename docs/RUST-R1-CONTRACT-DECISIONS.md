# R1: наблюдаемые контракты и решения по совместимости

Дата: 7 декабря 2026 года. **Статус: контрактная часть R1 завершена; работающий срез подтверждён Windows/Linux CI. Выбранные решения не закрывают последующую реализацию всех строк функциональной матрицы.** Итоговые доказательства: [CI evidence](evidence/rust-r1/ci-47757105494/README.md).

Реестр требований остаётся в [RUST-PARITY-MATRIX.md](RUST-PARITY-MATRIX.md). Здесь записаны наблюдения Bun corpus и выбранные контракты последующей реализации. «Контракт выбран» и «функция реализована/проверена» — разные состояния. Полный интерфейс, индексирование, экспорт и переключение поставки остаются в R2–R6 согласно [основному плану](RUST-MIGRATION-PLAN.md).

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

Историческая повторная запись corpus выполняется в отдельном checkout указанной capture revision; в текущей native-ветке production TypeScript backend удалён. Существующие fixtures не перезаписываются при проверке Rust. Команды для исторического checkout:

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

## 4. Выбранные решения D-*

Решения зафиксированы в [RUST-R1-TARGET-CONTRACT.md](RUST-R1-TARGET-CONTRACT.md), редакция `rust-v1`. Реальные старые результаты находятся в [policy-baseline.json](../test/fixtures/rust-migration/policy-baseline.json): 160 numeric codec случаев, 22 URI, 15 graph и 24 search вызова. Целевые примеры находятся отдельно в [target-contracts.json](../test/fixtures/rust-migration/target-contracts.json). Различие между выбором интерфейса и его реализацией сохраняется.

| Решение | Принятое поведение | Реализация / проверка |
|---|---|---|
| D-SEARCH-FLAGS | Четыре режима; прежний branch-specific LIKE, чувствительный LIKE и Rust regex; фильтры до limit, exact-first resolve. | 24 golden matcher cases и budgets проверены на настоящих SQLite/regex. Runtime search переносится в R2/R4. |
| D-FSM-DTO / D-FSM-VIEWS | Полный настоящий candidate DTO; full явно candidate-only, пять неподдерживаемых views возвращают ошибку; без State1/State2. | Контракт и ожидаемые JSON выбраны; реализация R4. |
| D-WORKSPACE | Capture на входе; hidden directory для всех 18 принимающих codecs; lexical path отдельно от canonical identity. | Текущие workspace tests проверяют основу; все tools/actions — R4. |
| D-PAGINATION | Общая POU+TYPE страница, binary name/kind/id; cursor g1 и строго прочитанное legacy decimal; limit ≥1. | SQL reference probe проверяет все страницы и порядок. Runtime graph — R2/R4. |
| D-INPUT | Таблица ranges/default/zero по каждому полю; integer JSON forms сохраняются, narrowing запрещён. | Старые 160 codec случаев записаны, новые schemas/issues зафиксированы. Runtime validators — R4. |
| D-URI | Прежний parser с literal plus, percent decoding значений, последним повторным key и явной malformed ошибкой. | 22 старых parser результата записаны; template reads — R4. |
| D-CANCEL | До commit rollback; после commit committed; dropped receiver не отменяет принятую SQL job; owned cleanup. | Storage/owner gate проверяет фундамент; full indexing/batch — R3. |
| D-RUNTIME / D-TELEMETRY | Schema v2, runtime discriminator, stream generation, count/byte budgets, gaps/reset и slow-client close. | Формат/лимиты выбраны; UI/WS integration и stress — R4/R5. |
| D-EXPORT-REPAIR / D-EXPORT-ATOMIC | Ownership, typed intent/staging, recovery до нового render, manifest потом cache, no-clobber новых страниц. | Системные rename/no-clobber probes прошли; exporter/crash-recovery — R4/R5. |
| D-EXPORT-NAMES / D-EXPORT-SNAPSHOT | Единый manifest mapping, безопасные имена/YAML; один DB snapshot на export job, source hash соответствует индексу. | Формат и конфликтные случаи выбраны; exporter — R4. |
| D-IDENTITY / D-SEMANTIC | Существующие ID/scope facts; обязательный Trust restart после delete; без неподтверждённой semantic freshness. | Граница scope выбрана; real Trust — R3/R5. |
| D-MCP-FRAME-LIMIT / D-MCP-SCALAR | 16 MiB frame, nesting budget, восстановление после ошибки; lone surrogate отвергается без подмены имени. | Реализованный transport и 62 внешних framing-проверок. |

Циклы не вводятся как новый D-CYCLE: GRAPH-01 сохраняет bounded traversal и результаты по глубине. Seed фиксирует цикл как проверку прежней семантики.

## 5. Граница доказательства

Дополнительный [source corpus](../test/fixtures/rust-migration/source-snapshots.json) содержит 35 реальных Bun случаев decoding/hash/UTF-16; Rust source tests сравнивают их без нормализации текста. [Framing corpus](../test/fixtures/rust-migration/mcp-framing.json) отделяет прежнее поведение от двух выбранных transport deltas. Signal/EOF с открытым input и заблокированным output проверяется на отдельном executable, а не только на mock transport.

Пробы целевого поиска/пагинации доказывают выбранные механизмы, но не публикуют несуществующий search/get_graph. Real Trust, полный набор 21 tool/resources, индексирование, export recovery, telemetry stress и Rust browser suite остаются этапами R2–R5. Итоговые checkout SHA, binary hash и результаты Windows/Linux R1 сохранены в [CI evidence](evidence/rust-r1/ci-47757105494/README.md); исторические Linux evidence не переписываются под новый бинарник.
