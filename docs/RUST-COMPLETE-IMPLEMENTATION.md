# Полный Rust-бэкенд

Дата: 7 декабря 2026 года. Ветка миграции: `migration/rust-complete`. Этот отчёт относится к полной реализации после R1; исторический [отчёт R1](RUST-R1-IMPLEMENTATION.md) сохраняет свой исходный объём проверки.

Продолжение от 8 декабря: [общий Rust-интерфейс для desktop и WASM](UI-RUST-MIGRATION.md) заменяет React frontend. Ниже сохранены исходные результаты завершения миграции бэкенда; они не являются подтверждением нового frontend. Его проверки, ограничения canvas и [замеры кадров](PERFORMANCE-DASHBOARD.md) учитываются отдельно.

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

Полная платформенная приёмка объединённого head `6ba9991` завершена в [CI 47857442835](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47857442835). GitHub собрал clean synthetic merge `216db8cc69c0814df0c6ca13253498b039015356` с тем же source tree. [Индекс приёмки](evidence/rust-complete/ci-47857442835/README.md) сохраняет реальные hashes, raw reports и ссылки на проверенные архивы.

| Проверка | Linux x64 | Windows x64 |
|---|---:|---:|
| Cargo workspace | 177 passed | 180 passed |
| Отдельные real Trust tests | 2 passed | 1 passed |
| UI unit / assertions | 35 / 116 | 35 / 116 |
| Product с Bun baseline | 634 passed, 0 failed | 634 passed, 0 failed |
| Existing DB upgrade / backup rollback | 28 passed | 28 passed |
| Paired full/edit/delete comparisons | 9/9 | 9/9 |
| Native browser | 18 passed | 18 passed |
| Extracted product | 595 passed, 0 failed | 595 passed, 0 failed |

Обе ОС прошли framing, shutdown, store-cost, native imports, поиск sibling Trust, освобождение executable handles и проверку отказа при поздней ошибке cleanup. Все шесть `real-reset/*` assertions прошли в основном product и в распакованном архиве: после `reset_graph(force=true)` обычная индексация неизменённых bytes восстанавливает все semantic rows без ошибочного skip.

Предыдущий Windows benchmark `352c9ed` остановился на неизвестном child PID. Его исходный отчёт не позволял определить процесс; причина остаётся недоказанной. Новый harness сохраняет identity и partial failure evidence, сохраняя прежний строгий verdict. В полном успешном запуске все шесть samples каждой ОС имеют пустые child lists до и после cold no-op. Старый failure не скрыт и не объявлен исправленным runtime-дефектом.

Дополнение [PR8](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/pull/8) отдельно прошло [CI №64](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47861612426) на точном head `3a0ffdd`: 180/183 Cargo tests и те же 634 product / 595 extracted-product checks на Linux/Windows. Оно сохраняет дополнительные HTTP/WS regressions, проверяет восстановление port file при ошибке URL publication, добавляет контекст startup errors и наблюдает discovery только после startup banner. Его artifacts и измерения перечислены отдельно; таблицы этого отчёта сохраняют привязку к `6ba9991`. История Windows startup failure и опровергнутой первой коррекции остаётся в [continuation evidence](evidence/rust-complete/continuation/README.md).

Эти доказательства относятся к указанным artifacts и corpus. Последующие документационные commits не переименовывают прежние бинарники. Слияние исходников и готовность поставки не означают, что рабочий OpenCode пользователя уже переключён или опубликован tag/release; порядок установки и проверенного возврата описан в cutover guide.

## Контракт и известные границы анализа

Редакция API — `rust-v1`; [target contract](RUST-R1-TARGET-CONTRACT.md) содержит все D-* изменения. ID и extraction version 1 сохранены. FSM показывает реальные candidates и честно сообщает, что извлечение states/transitions ещё не реализовано. Структурный data flow не обещает вычисление всех значений программы. При изменении signature/type/build LSP не заявляется полная semantic invalidation всех callers; удаление/rename, durable references и адресный relink проверяются отдельно.

Индексирование сохраняет имеющиеся extraction semantics, включая их границы. Изменение qualified identity, более богатые поля/variable lists и полноценный CASE extractor требуют отдельного изменения модели и fixtures. Успешная миграция runtime не является заявлением о новом уровне ST-анализа.

Для source действует лимит 4 MiB на файл с явной ошибкой. Telemetry и очереди ограничены, UI сообщает о gaps/reset. Экспорт принимает владение только по manifest/intent; старый vault без подтверждённого ownership автоматически не перезаписывается. Подробности и процедура перехода — в [cutover guide](RUST-CUTOVER.md).

## Размер и производительность

Измерения [CI 47857442835](evidence/rust-complete/ci-47857442835/README.md) сравнивают отдельные Bun/Rust executable на одной машине внутри каждой платформы, с одинаковым pinned Trust и трёхфайловым ST corpus.

| Метрика, Rust / Bun | Linux | Windows |
|---|---:|---:|
| Application, MiB | 11,34 / 105,44 | 12,98 / 111,32 |
| Application RSS / working set, median MiB | 13,727 / 69,621 | 10,184 / 49,438 |
| Startup median, мс | 3,028 / 71,680 | 17,634 / 106,911 |
| Full index median, мс | 186,757 / 252,161 | 261,005 / 292,596 |
| First export median, мс | 7,148 / 2,317 | 93,247 / 5,434 |
| Incremental export median, мс | 3,848 / 0,556 | 41,527 / 1,634 |
| Incremental export p95, мс | 4,285 / 0,738 | 46,423 / 2,316 |

Trust измеряется отдельно от приложения. Linux использует VmRSS, Windows — WorkingSetSize; между ОС эти величины не объединяются. Source/Trust revisions, binary/UI hashes и raw samples сохранены в manifests и paired reports.

**Общего ускорения всех операций нет.** Экспорт существенно медленнее; на Windows также выросли warm no-op, edit, delete и references median. [Разбор производительности](evidence/rust-complete/performance-review.md) перечисляет все ухудшения свыше 10%, абсолютные значения, исходные и повторные серии. В новой Linux-серии сохранён export maximum 315,877 мс, не видимый в p95. Гарантии ownership/source checks и recoverable staged publication сохранены. Это принятая стоимость текущей реализации, а не утверждение об исчезновении хвостов или о промышленном SLA.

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
