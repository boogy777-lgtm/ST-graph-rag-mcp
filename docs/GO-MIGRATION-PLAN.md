# План миграции бэкенда ST Graph RAG на Go

> **Историческая альтернатива. Заменён основным [планом миграции на Rust](RUST-MIGRATION-PLAN.md) по решению пользователя от 7 декабря 2026 года.** Этот документ не задаёт текущую очередь реализации. Подготовительный этап объединения CLI выполнен и используется Rust-планом; перенос на Go не выполняется.

Дата исходного документа: 7 декабря 2026 года. Go-бэкенд не реализован. Ниже сохранён первоначальный вариант для истории решений.

Связанные документы: [целевая архитектура](GO-BACKEND-ARCHITECTURE.md), [аудит и измерения текущего бэкенда](BACKEND-INCREMENTAL-AUDIT.md), [действующая архитектура](ARCHITECTURE.md).

## 1. Цель и исходная точка

Цель — один компактный исполняемый файл для MCP-сервера, dashboard API и экспорта Obsidian, с явным владением ресурсами и проверяемой инкрементальной индексацией. Go заменяет серверную часть TypeScript/Bun. Trust LSP остаётся закреплённым Rust-компонентом, React dashboard — браузерным приложением, SQLite — форматом хранения графа.

Базовая ревизия до объединения CLI: [`dad19746ac388333308b78b786ed69203afc2715`](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/commit/dad19746ac388333308b78b786ed69203afc2715). Она включает PR №1 и №2. Закреплённый Trust LSP: `6666e94ca8231ba45d951137b086dabe9f1ab66b`. В [проверенном Windows CI](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47687033788) прошли 85 backend-тестов / 453 assertions, 28 UI unit-тестов и 17 браузерных тестов. Это исходная регрессионная база, а не утверждение о полноте будущего Go-порта.

Размеры старой Windows-поставки: MCP — 111,3 МиБ, отдельный экспортёр — 110,1 МиБ. Обе программы включают Bun runtime. Размер ZIP не равен сумме распакованных executable и измеряется отдельно.

**G0 выполняется отдельным подготовительным изменением сейчас:** оба режима объединяются в один Bun executable. Остальные этапы описывают будущую реализацию Go и не считаются выполненными публикацией этого документа.

После завершения G0 его merge SHA и артефакт фиксируются в G1 как новый эталон CLI и размера. Сравнение Go проводится с этим однобинарным эталоном, чтобы не приписывать Go экономию от уже удалённой второй копии runtime.

## 2. Решения по архитектуре

| Область | Принятое направление | Зачем |
|---|---|---|
| Компоновка | Один `cmd/st-graph-rag`, ручная сборка зависимостей в composition root | Понятный порядок создания и закрытия; зависимости видны в сигнатурах |
| Предметная логика | Типизированные значения и чистые функции: снимок → факты → план публикации | Алгоритмы можно проверить без запуска MCP, SQLite или LSP |
| Владение состоянием | Конкретные структуры с методами: workspace, SQLite store, LSP session, job session | Ресурс создаёт, использует и закрывает один владелец |
| Выбор операции | Неизменяемые реестры CLI-команд, MCP-tools, HTTP-маршрутов, query handlers, шаблонов | Новая операция добавляется записью и обработчиком, не каскадом ветвлений |
| Контракты зависимостей | Малые интерфейсы у потребителя и типизированные function types | Подмена нужна только в реальной точке вариативности |
| Индексация | Явный последовательный workflow с typed stage results и одним writer на workspace | Нет гонки публикации разных ревизий и второго пути записи для batch |
| Хранение | `database/sql`, SQLite, явные SQL-запросы и транзакция на файл | Сохранение схемы и известных границ атомарности |
| Протокол MCP | Официальный Go SDK + адаптер совместимости входов и результатов | Переносится существующий продуктовый контракт |
| Dashboard | `net/http`, отдельный WebSocket adapter, существующий frontend через `go:embed` | Готовый UI сохраняется; серверный JS runtime в поставке не нужен |
| Экспорт | Согласованный снимок данных, `text/template`/реестр renderers, атомарные записи | Формат страниц и инкрементальный cache проверяются независимо от транспорта |

Go использует короткие `if err != nil`, проверки предусловий и конечные `switch` для локального разбора вариантов. Требование лаконичности относится к архитектуре выбора поведения: одинаковые проверки не размножаются по 21 обработчику. Не создаются собственные DSL, workflow framework, runtime plugin loader, reflection-based DI, универсальный repository для всех сущностей или event bus для каждого внутреннего вызова.

Идиомы и механизмы раскрыты в [архитектурном документе](GO-BACKEND-ARCHITECTURE.md). Контрольный вопрос review: можно ли объяснить путь одной операции через обычные функции и явных владельцев, не изучая скрытые правила собственного framework?

## 3. Что обязательно сохранить

| Контракт | Условие приёмки |
|---|---|
| Запуск OpenCode | Запуск без аргументов остаётся MCP stdio; stdout содержит только протокол |
| Единый CLI | `serve`, `export-obsidian`, help/version и коды завершения соответствуют G0 |
| MCP | Все 21 tool, опубликованные schemas, принимаемые параметры, defaults, envelopes, ошибки и resources проверены внешними fixtures |
| UI | Те же HTTP-маршруты, payloads, WebSocket events/replay и пользовательские действия |
| SQLite | Схема v5 и extraction version рассматриваются отдельно; переход на другой язык сам по себе не меняет формат |
| Идентичность | Сохраняются ID, пути, регистр, URI, позиции и привязка symbolic reference к целевому файлу |
| Инкремент | Неизменённый hash + extraction version пропускает анализ и запись до запуска LSP |
| Атомарность | Граф, references, hash/version и диагностический снимок фиксируются одной транзакцией |
| Диагностика | Полученное пустое множество очищает старую диагностику; отсутствие публикации прерывает индексирование без публикации нового графа/hash |
| Очередь | Direct, full, batch, reset и shutdown используют одного владельца мутаций workspace |
| LSP | Двунаправленный JSON-RPC, независимые ID запросов, capabilities, timeout/cancel и ожидание выхода процесса |
| Удаление файла | Сохраняется обход дефекта pinned LSP: завершить старую сессию до анализа dirty caller |
| Графовые запросы | Ограниченный обход циклов/ромбов; impact возвращает минимальную глубину; направления наследования сохраняются |
| Экспорт | YAML, Markdown, wikilinks, Mermaid, имена файлов и SHA-cache совпадают по утверждённому контракту |

Особенности, которые легко потерять при механическом переводе:

- `directory` скрыт из опубликованных schemas, но принимается частью обработчиков. Опубликованная схема и принимаемый codec — разные объекты проверки.
- Только часть Zod schemas строгая; остальные могут удалять неизвестные поля. Глобальное `DisallowUnknownFields` изменит существующее поведение.
- Результаты tools проходят `ToolDispatcher.stripInternalFields` и `WorkspaceManager.normalizePaths`: удаляются внутренние ID/служебные поля, сокращаются некоторые типы, учитывается `MCP_ABSOLUTE_PATHS=1`. Resource responses идут другим путём. Для них нужны разные fixtures, а не один общий encoder по предположению.
- MCP `_meta.progressToken` и `notifications/progress` проверяются отдельно от HTTP/WS telemetry: string/number token, включая `0`, current/total/message и поведение завершения/ошибки.
- Отсутствующее поле, `false`, `0`, пустой массив и `null` проверяются отдельно. Нельзя заменить optional boolean простым zero-value и потерять default.
- Есть два статических MCP resource и три template. Текущая форма `resources/list` проверяется на реальном wire; нормализация под другой SDK требует явного решения о совместимости.
- LSP-координаты и JavaScript-строки используют согласованную с протоколом систему позиций. Go byte offsets и rune indices нельзя подставлять вместо UTF-16 offsets. Нужны fixtures с кириллицей, символами вне BMP, CRLF и BOM.
- Нормализация пути не должна заново менять identity уже удалённого файла. Windows drive case, UNC, короткие пути и Linux symlinks проверяются раздельно.
- Нельзя сравнивать только число сущностей: одинаковые количества не доказывают правильность целей рёбер, diagnostics или принадлежности source-фактов.
- Telemetry `server_started` содержит `bunVersion`. Go не сообщает вымышленную версию Bun: совместимость этого поля и добавление сведений о Go фиксируются как явная дельта wire-контракта в G1.

Атомарная замена файлов экспорта — целевое улучшение Go-версии, а не подтверждённое свойство baseline: текущие exporter/cache используют `writeFileSync`. G1 фиксирует прежние форматы, G4 отдельно проверяет новое поведение при сбое между записью страницы и публикацией cache. База сравнения форматов не должна скрывать такой сбой.

Неполнота существующего анализа — qualified ID вложенных методов, полная семантическая инвалидация callers и ограничения type dependencies — остаётся в отдельном backlog. Улучшение этих правил требует собственной версии/fixtures и не маскируется как «эквивалентный перенос».

## 4. Пакеты работ и порядок

Каждый пакет заканчивается работающим результатом и доказательствами. Число пакетов не является оценкой количества диалогов или дней.

| Этап | Результат | Зависит от | Критерий завершения |
|---|---|---|---|
| **G0. Один executable на Bun** | Общий CLI и один compile output; обновлённые build/release/smoke/docs | Текущий main | Compiled CLI/export/MCP smoke и Windows CI зелёные; измерены raw/ZIP размеры |
| **G1. Контракты и технологическая проверка** | Contract corpus, закреплённый Go toolchain, SDK/SQLite feasibility spike, ADR выбора драйвера | G0 | Нет необъяснённых protocol gaps; проверены SQLite close/cancel/WAL и release size на Windows/Linux |
| **G2. Хранилище и запросы** | Go store, транзакционная публикация файла, symbolic resolution, все query handlers | G1 | Storage/graph parity, миграция копии БД, rollback, bounded queries и парные замеры |
| **G3. LSP и индексация** | Workspace owner, двунаправленный LSP client, чистая extraction logic, index/reset/batch/shutdown | G1; интеграция с G2 | Real-LSP E2E, edits/rename/delete, отмена и завершение процессов, fresh/incremental equivalence |
| **G4. Полный продуктовый интерфейс** | 21 MCP tool, resources, HTTP/WS dashboard, CLI и Obsidian export | G2 + G3 | Полный внешний corpus и прежние UI/browser tests проходят на Go executable |
| **G5. Сравнение и подготовка поставки** | Windows/Linux release builds, paired benchmarks, compatibility report, инструкции перехода | G4 | Все проверки из раздела 6; доказательства привязаны к конкретному SHA |
| **G6. Переключение и удаление старого backend** | Go — основной сервер; TS runtime backend выведен из поставки | G5 | Проверены переключение и откат; runtime не зависит от Bun; frontend build сохранён |

### G0 — объединение существующих программ

Сделать `src/index.ts` тонкой точкой входа, а определения команд — пассивными до вызова. Help, version, неизвестная команда и разбор аргументов не запускают dashboard, LSP и не создают БД. Server запускается только обработчиком `serve`; отсутствие команды выбирает его для совместимости OpenCode.

`export-obsidian` использует существующий exporter через публичную границу модуля и закрывает SQLite в `finally`. Отдельный `obsidian-export.exe` больше не собирается и не включается в архив. Скрипты запуска перенаправляются на новую подкоманду; старый путь executable и удалённый npm alias явно описываются в migration note.

Compiled smoke проверяет реальный экспорт из непустой временной БД, CLI errors/help/version, а также прежний MCP handshake, версию, 21 tool, empty index без LSP и health. Проверка «бинарник обязан быть больше 50 MB» заменяется проверкой поведения: малый корректный бинарник не является ошибкой.

Локальная проверка реализации G0 на Linux/Bun 1.4.5: один executable **110 561 456 байт (105,440 МиБ)**, 88 backend-тестов / 489 assertions, typecheck, lint и compiled smoke прошли. Smoke также проверяет освобождение dashboard при неудачной публикации служебных файлов. Real-LSP интеграция и Windows-поставка проверяются отдельным обязательным CI; Linux-размер нельзя напрямую вычитать из прежних Windows-размеров.

### G1 — сначала доказать пригодность стека

1. Зафиксировать post-G0 SHA, UI assets, pinned Trust SHA, текущие schemas, representative DB и сырой protocol corpus. Отдельно записать wire-normalization, а не выводить её из комментариев.
2. Выбрать актуальную стабильную Go toolchain, закрепить версию в CI и `go.mod`; зафиксировать версии зависимостей и `go.sum`. Использовать `-mod=readonly` в проверках. Версия выбирается по требованиям SDK и поддержке ОС в момент реализации, а не объявляется этим планом уже установленной.
3. Собрать небольшой вертикальный срез: MCP stdio + один настоящий typed handler + SQLite transaction/query + embedded HTTP asset + lifecycle. Это проверка сборки и границ, не самостоятельный второй продуктовый сервер.
4. Сравнить `modernc.org/sqlite` и `mattn/go-sqlite3` на одной схеме и одинаковых сценариях. Приоритетный кандидат — CGO-free `modernc`, решение остаётся открытым до замеров и Windows resource tests. Для CGO-варианта явно проверить C toolchain, DLL/import dependencies и воспроизводимость сборки.
5. Проверить, позволяет ли официальный MCP SDK воспроизвести реальный advertised/accepted contract, errors и resources. Любой gap получает конкретную adapter strategy или явно согласованное изменение протокола; молчаливый переход к новым defaults запрещён.
6. Выпустить ADR с выбранным драйвером, версиями, фактическим размером и ограничениями. Удалить отвергнутые варианты после решения, оставив измерения.

Техническая цель для планирования: **не более 35 МиБ** для Windows x64 release executable приложения, включая SQLite и встроенный UI, без Trust LSP и внешних debug-symbol файлов. Это целевой бюджет, не измеренный результат и не обещание. Если минимальный пригодный срез его превышает, G1 пересматривает состав зависимостей/бюджет до полного переноса.

### G2 — перенести транзакционный механизм, затем запросы

Базовый writer — один physical connection на workspace; `sql.DB` сам по себе является pool. Ограничение `SetMaxOpenConns(1)` и настройки каждой connection должны быть явными. Внутри transaction используются только `Tx`-методы: вызов `DB.Query` из этой области может ждать уже занятую собственную connection.

Текущая Bun-реализация допускает вложенные transaction wrappers при публикации файла. Go-перенос использует один внешний `*sql.Tx`, переданный операциям UOW и записи diagnostics; внутренние методы не вызывают собственные `BeginTx`/`Commit`. Это сохраняет единую границу атомарности и исключает ожидание второй connection, которой у writer нет.

Перенести текущую последовательность per-file publication: валидация ownership и ID, upsert оставшихся POU/TYPE, удаление исчезнувших определений, замена дочерних фактов файла, сохранение references, адресное разрешение затронутых имён, запись file hash/version и диагностики, commit. Не читать все ID проекта для небольшого обновления.

Перенести запросы по именованным операциям. Для complex queries использовать явный SQL или ограниченный алгоритм на проекции графа. Сохранить dedup semantics, depth limits, cursor и порядок там, где он является контрактом. Общий query engine не должен интерпретировать произвольные пользовательские имена таблиц/полей.

Проверять настоящую SQLite в temp-файлах: rollback, foreign keys, v4→v5, close/rename/delete на Windows, unresolved references, same-name ambiguity, pinned target identity, exact graph projection после incremental и fresh rebuild. Mock SQL driver не заменяет эти проверки.

### G3 — перенести владение ресурсами и анализ

Workspace имеет один владеющий объект с очередью мутаций и конечным жизненным циклом. Batch удерживает свою позицию в очереди; reset не разрывает его между файлами. Нужны bounded admission, наблюдаемый результат задачи и явные правила отмены до приёма, в очереди, во время LSP и около commit.

Чтение source/hash и получение LSP данных происходят до SQLite transaction. Каждое чтение даёт один immutable-by-convention source snapshot. Чистые функции получают снимок и возвращают facts; effectful слой исполняет план. Срезы/maps не публикуются для конкурентной мутации после передачи владельцу.

LSP transport должен выдерживать неполные/склеенные frames, UTF-8 byte length, server requests с совпадающими клиентскими ID, неизвестный метод, process exit во время запроса, late replies и отмену. Один владелец вызывает `Cmd.Wait`; stop ожидает фактического завершения и удаляет все pending requests. Таймауты ограничивают ожидание, не заменяют readiness/revision checks.

В первой Go-версии workspace индексируется последовательно. Параллельное чтение или анализ вводится позже только для измеренного bottleneck и с проверкой publication revision. Другая реализация языка не является основанием немедленно распараллелить единственный LSP и writer.

До исправления и отдельной проверки upstream дефекта сохраняется retirement LSP после обнаруженных удалений. Оно не сбрасывает SQLite-граф и не выполняется при обычной правке/no-op.

### G4 — подключить интерфейсы к общим use cases

MCP, HTTP и CLI получают одинаковые application services. Обработчик отвечает за decode/validate → вызов → encode, а не за открытие БД или запуск второго индексатора. Общие transport concerns — error mapping, logging и telemetry — оформляются небольшими typed wrappers.

Перенести все tools/resources и dashboard routes из corpus G1. WebSocket delivery имеет bounded buffer и определённый slow-client policy; потеря промежуточного progress не должна терять terminal state операции. Shutdown HTTP отдельно завершает WS connections и ожидает их goroutines.

Экспорт читает согласованный graph snapshot, затем закрывает read transaction и выполняет render/write. Нельзя держать SQLite transaction на время записи большого vault. Проверяются JSON stats, full/incremental modes, filename escaping, links, Mermaid, cache и замена файлов на Windows. Для публикации выбирается и проверяется платформенный механизм: временный файл и `os.Rename` сами по себе не дают гарантии атомарной замены на всех ОС. Отдельно проверяются сбой записи и восстановление согласованности страниц с cache.

Frontend сохраняет свой TypeScript/Bun build workflow. Готовые assets встраиваются в Go executable. Наличие Bun на машине разработчика для сборки React не означает зависимости установленного сервера от Bun.

### G5 — доказать эквивалентность и измерить выигрыш

Запускать один и тот же внешний harness на эталоне post-G0 и Go candidate. Каждый вариант получает собственный workspace, БД и vault. Производные результаты нормализуются только по заранее перечисленным нестабильным полям — temp-root, session ID и времени создания. Нельзя сортировкой скрывать потерю гарантированного порядка или удалением полей маскировать разницу diagnostics/edges.

Windows проверяет реальный pinned LSP, все команды и файловые ресурсы. Linux проверяет тот же набор переносимых контрактов; `go test -race` выполняется на поддерживаемом CI runner/toolchain с необходимыми dependencies, даже если production binary собирается без CGO. Проверяется именно скомпилированный release executable из архива.

К моменту G5 запрещены временные «успешные» handlers, пустые results вместо неподдержанного метода, fallback на Bun backend и отключённые parity assertions. Незавершённая функция явно блокирует переключение.

### G6 — переключение с возможностью возврата

1. Остановить старый сервер и дождаться завершения LSP, индексации и SQLite. Не запускать TS и Go writers на одной рабочей БД одновременно; старый сервер не обязан понимать новый process lock.
2. Создать согласованную резервную копию БД/настроек: закрытая БД после корректного завершения либо SQLite backup API. Копирование одного `.db` при активном WAL не является корректной процедурой backup.
3. Проверить Go на отдельной копии и выполнить startup/query/no-op/change/export/stop сценарий.
4. Переключить путь запуска OpenCode на verified Go artifact. Сохранить предыдущий executable и backup до завершения приёмки.
5. При несовместимом изменении схемы откат использует backup. При сохранённом формате всё равно проверить round trip Go→TS на копии, включая refs, metadata и extraction version.
6. После подтверждения убрать TS runtime backend и зависимости из серверной поставки. Сохранить UI toolchain, fixtures, benchmarks и исторические отчёты. Обновить AGENTS/rules так, чтобы Bun-only правило больше не распространялось на новый Go backend.

## 5. Инвентарь операций для parity

| Группа | Имена |
|---|---|
| Индексация/состояние | `index`, `batch_index`, `health`, `reset_graph`, `get_version` |
| Поиск/связи | `search`, `references`, `call_hierarchy`, `call_chain`, `impact_analysis` |
| Анализ | `variable_flow`, `fb_instances`, `global_vars`, `metrics`, `state_machine`, `data_flow_graph` |
| Проекции графа | `list_file_entities`, `get_graph`, `get_entity_source`, `detect_code_clones` |
| Экспорт | `obsidian_export` |

G1 дополняет этот список точными schemas и fixtures. Также фиксируются MCP initialization/capabilities, resources/list/read, HTTP endpoints, WebSocket protocol, version/features и CLI. Список HTTP/resources выводится из действующих registries/handlers и compiled protocol trace; устаревшие числовые комментарии не считаются спецификацией.

## 6. Измерения и критерии допуска

| Проверка | Как измерять | Требование |
|---|---|---|
| Размер приложения | Bytes release executable; отдельно debug symbols, assets, Trust LSP/HIR и ZIP | G1 size budget и объяснение состава; выигрыш относительно post-G0 |
| Startup | Spawn → MCP initialize/tools/list; холодный запуск отдельно от прогретого | Сырые samples, median/p95; отсутствие startup side effects для help/version |
| No-op | Полный scan неизменённого проекта | Ноль LSP startup для холодного workspace, ноль graph writes; scan/hash учитываются во времени |
| Малое обновление | Те же datasets и последовательности из storage benchmark | Время не растёт из-за полного materialization всех IDs |
| Полная индексация | Один реальный ST corpus и pinned LSP, cold/warm раздельно | Одинаковые поддерживаемые facts; время LSP отдельно от хранения |
| Графовые запросы | Циклы, ромбы, широкие frontier, depth bounds | Правильная проекция; нет перечисления всех путей и unbounded traversal |
| Память | Server и child LSP отдельно, idle и peak | Нет утечки goroutines/connections между повторными workspace cycles |
| Прерывание/закрытие | Cancel, queued reset, broken pipe, server crash, slow subscriber | Нет висящих requests, частичного commit и удержания Windows файлов после закрытия |
| UI/экспорт | Existing unit/browser suites + binary export fixtures | Сохраняются действия, форматы и инкрементальная семантика |

Для paired benchmarks: одна машина, одинаковые данные, режим сборки, SQLite settings и LSP; чередование TS/Go; не менее трёх пар, сырые измерения и соответствующие SHAs. Предыдущие цифры ускорения SQLite относятся к оптимизации TypeScript backend и не переносятся автоматически на Go.

Ориентир регрессионного допуска — отсутствие устойчивого ухудшения median/p95 более 10% в значимых сценариях за пределами измеренного шума. Это проектный порог для review, не универсальная физическая гарантия. Его уточняют по G1 baseline до оценки кандидата. Различия из-за драйвера, cache state или cold LSP объясняются отдельно; графовая корректность не обменивается на скорость.

## 7. Параллельная работа и правила завершения

После G1 можно вести G2 и транспортную/чистую часть G3 параллельно, используя согласованные типы snapshot/facts/publication. Полная индексация объединяется после готовности store. В G4 MCP и dashboard/export могут разделяться между исполнителями, но общий application service и wire fixtures остаются едиными.

Каждый пакет сдаётся с кодом, содержательной проверкой, независимым review, изменёнными контрактами/ограничениями и измерениями там, где заявлен эффект. Не требуются отдельные тесты на каждую тривиальную обёртку; приоритет — реальные границы ресурсов, данные и протокол. Пакет не заканчивается только skeleton-кодом и обещанием дописать обработчики позднее.

## 8. Источники решений

- [Go: interfaces у потребителя, concrete implementations](https://go.dev/wiki/CodeReviewComments#interfaces).
- [Effective Go: методы, интерфейсы, функции](https://go.dev/doc/effective_go).
- [Go database/sql: соединения](https://go.dev/doc/database/manage-connections) и [транзакции](https://go.dev/doc/database/execute-transactions).
- [Официальный MCP Go SDK: server guide](https://github.com/modelcontextprotocol/go-sdk/blob/main/docs/server.md).
- [modernc SQLite](https://modernc.org/sqlite/) и [mattn/go-sqlite3](https://github.com/mattn/go-sqlite3).
- [Go context](https://go.dev/blog/context), [bounded pipelines/cancellation](https://go.dev/blog/pipelines), [Cmd.Wait](https://pkg.go.dev/os/exec#Cmd.Wait).
- [Race detector](https://go.dev/doc/articles/race_detector), [управление зависимостями](https://go.dev/doc/modules/managing-dependencies).
- [Встраивание файлов](https://pkg.go.dev/embed), [text/template](https://pkg.go.dev/text/template), [HTTP shutdown](https://pkg.go.dev/net/http#Server.Shutdown), [ограничения os.Rename](https://pkg.go.dev/os#Rename).
- [LSP position encoding](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#position), [SQLite backup API](https://www.sqlite.org/backup.html).

Ссылки на внешние SDK описывают механизмы. Конкретные версии, поддержка платформ и фактические показатели закрепляются при G1; их наличие в этом плане не означает завершённый прототип.
