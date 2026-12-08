# Интеграция параллельной разработки и производительность Rust

Дата: 8 декабря 2026 года.

## Состояние двух ветвей

На начало этой работы общий результат уже находился в `main` на `50f94c89a457f402f42741fcb023e9ba95e9f656`. Проверка графа Git и разрешённых конфликтов подтвердила сохранность изменений обеих сессий.

| PR | Исходный head | Как вошёл в общий результат |
|---|---|---|
| [№7](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/pull/7) | `aa9d7b122a6c5cf25716a3a56e5731a778938f3b` | Через `352c9ed` в ветку полного Rust-бэкенда |
| [№6](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/pull/6) | `603efe1558acdbf8b5655908c1a5b78a16873c4e` | Через `8e2b597` в `main`; дерево merge совпадает с head |
| [№8](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/pull/8) | `b0cbb13b262a33f591c7bb514a42f7e1c613688b` | Через `50f94c8` в `main`; дерево merge совпадает с head |

Все перечисленные heads и первоначальные изменения `22e27e9`, `41997ef`, `36ad853` являются предками исходного `main`. Его tree — `c801142077cf7c0e7ecc6ad0cddf95616032b534`. Trust gitlink сохранён на `6666e94ca8231ba45d951137b086dabe9f1ab66b`.

В промежуточном merge действительно терялись самостоятельные HTTP aggregate/ordering и WebSocket shutdown regressions. Коммит `654a9c7` уже восстановил их до этой работы. В текущем `http_rust_backend.rs` сохранены оба теста и отдельный slow-client/backpressure test. Общий набор D-* контрактов обеих ветвей сохранён. Конфликт `call_chain_from` разрешён с передачей существующего `&Connection`, поэтому составная проекция не теряет единый read snapshot.

Новая работа начинается от этого общего состояния; повторное слияние старых ветвей не требуется.

## Проверенный принцип OpenECraft

Фактическое имя upstream-ветки — `develop`. Исследован [OpenECraft@56b848a8cfeb08e82aa49fd000d9eefc806df719](https://github.com/nilres/OpenECraft/tree/56b848a8cfeb08e82aa49fd000d9eefc806df719).

В [query Db](https://github.com/nilres/OpenECraft/blob/56b848a8cfeb08e82aa49fd000d9eefc806df719/crates/openecraft-query/src/db.rs) равный input не повышает revision; memo различает `verified_at` и `changed_at`; равный производный результат не заставляет пересчитывать его потребителей. [IndexDb](https://github.com/nilres/OpenECraft/blob/56b848a8cfeb08e82aa49fd000d9eefc806df719/crates/openecraft-core/src/index/query.rs) использует известный ChangeSet и стабильные page keys. Эти механизмы обосновывают повторное использование уже проверенного результата и уменьшение единицы повторной работы. Disk cache, eviction и полная property-level гранулярность не объявляются завершёнными свойствами OpenECraft.

Для ST применён тот же принцип внутри существующих владельцев SQLite и export. Новый универсальный query engine не вводится.

## Изменённые механизмы

| Путь | Раньше | Теперь | Сохраняемый контракт |
|---|---|---|---|
| No-op indexing | Общий `files()` и затем отдельный DB job/SELECT для каждого файла | Один каталог на операцию; повторный read только после удаления файлов | Skip требует source hash и extraction version; dirty callers после удаления попадают в обновлённый каталог |
| Смена пути LSP | N отдельных invalidation transactions и отдельная запись пути | Один typed `ConfigureAnalyzer` job и одна transaction | Path, dirty flags и graph revision откатываются вместе; одинаковый path не пишет строки |
| Preflight → publish | Записываемая страница рендерится дважды | До 16 MiB allocation capacity готовых bytes переносится в публикацию | При переполнении бюджета повторный render из immutable snapshot; target/hash проверки сохранены |
| Manifest batch | Полный prospective manifest повторно клонируется, проверяется и сериализуется | Проверенные manifest и bytes передаются из validation в publication | Проверка intent, identity, size и next revision остаётся до target writes |
| Повторный manifest read | Повторный JSON parse/validation при тех же bytes | Сначала SHA-256 фактически прочитанных bytes; равенство завершает повторную проверку | Другие bytes проходят полный semantic comparison; повреждение, удаление и чужое изменение конфликтуют |
| Unix atomic write | Два file sync без записи содержимого между ними | File sync до persist и parent-directory sync после него | На всех `not(unix)` платформах второй file sync сохранён |

Удаление второго Unix sync проверено по pinned tempfile 3.27.0: Unix persist выполняет rename/link/unlink без записи новых bytes; Windows persist меняет temporary attribute. Windows-вариант этой операции не ослаблен.

Ранее существовавший пропуск одинаковых `ManifestPage` в `publish` сохранён и не приписывается этому изменению.

## Парный локальный замер

[Сырые данные](evidence/parallel-integration/native-incremental-linux.json) · [Происхождение бинарников и хеши исходников](evidence/parallel-integration/local-build-provenance.json).

Два независимых native release executable: исходный общий `main` и рабочее дерево с этими изменениями. Candidate собран до commit; embedded revision указывает на baseline, а конкретное измеренное содержимое определяется SHA-256 executable и списком хешей исходников. CI отдельно собирает опубликованный commit. Исторические результаты Bun не переписаны.

На каждом размере выполнены три пары AB/BA/AB. Тёплые серии содержат 21 sample на executable, холодный index, first export, edit export и analyzer change — по три. p95 при n<20 не вычисляется. Каждый executable создаёт настоящую SQLite schema, затем при остановленном сервере harness заполняет детерминированные facts, источники и hashes. Это измерение повторной работы native backend на синтетической базе; запуск LSP и стоимость extraction в эти числа не входят.

Index corpus содержит N отдельных ST-файлов. Export corpus содержит один ST-файл с N POU, переменными и цепью CALLS. Измеряется полный MCP request/response. Analyzer change включает batch admission, polling с интервалом 1 ms, scan с исключением исходников и проверку наличия известных файлов; startup исключён.

| Размер | Операция | n / executable | Baseline median / p95, ms | Candidate median / p95, ms | Изменение median |
|---:|---|---:|---:|---:|---:|
| 100 | Первый полный export | 3 | 10.679 / — | 12.203 / — | +14.27% |
| 100 | Повторный incremental export | 21 | 4.715 / 11.323 | 4.031 / 5.567 | -14.50% |
| 100 | Export после правки одной POU | 3 | 5.646 / — | 6.258 / — | +10.84% |
| 100 | Смена анализатора без анализа | 3 | 11.517 / — | 4.331 / — | -62.40% |
| 100 | Холодный no-op index | 3 | 14.653 / — | 9.758 / — | -33.41% |
| 100 | Тёплый no-op index | 21 | 8.543 / 10.775 | 4.864 / 6.432 | -43.07% |
| 1000 | Первый полный export | 3 | 126.161 / — | 89.005 / — | -29.45% |
| 1000 | Повторный incremental export | 21 | 33.972 / 37.840 | 29.644 / 35.493 | -12.74% |
| 1000 | Export после правки одной POU | 3 | 52.525 / — | 41.661 / — | -20.68% |
| 1000 | Смена анализатора без анализа | 3 | 82.011 / — | 8.464 / — | -89.68% |
| 1000 | Холодный no-op index | 3 | 83.349 / — | 41.880 / — | -49.75% |
| 1000 | Тёплый no-op index | 21 | 76.849 / 92.910 | 39.684 / 50.923 | -48.36% |

Все 24 запуска и 12 парных сравнений прошли. No-op не меняет SQL facts, timestamps, metadata, WAL или SQLite data_version и не запускает LSP. После смены анализатора dirty становятся все файлы, остальные facts/hash/clocks сохраняются. Непрозрачная graph revision сравнивается по монотонности, а реальные значения сохранены: baseline делает N bumps, candidate один.

Export сверяет реальные Markdown bytes, manifest hashes и точную cache projection. Неизменившийся export записывает только `_index.md`; правка одной POU меняет одну entity page, и итог равен независимому full export в новый vault. Только временный workspace prefix нормализуется в Markdown; source/code bytes не исключаются.

Исходная серия содержит рост median на небольшом corpus: first export 100 POU +14.27%, edit export 100 POU +10.84%. Это три наблюдения на executable; они сохранены без удаления выбросов и не объявляются улучшением. Для проверки устойчивости этих двух увеличений выполнена отдельная [дополнительная серия](evidence/parallel-integration/native-export-100-followup-linux.json) на тех же executable: восемь пар с равным числом AB/BA и три тёплых sample на пару. Исходная серия не заменялась. Все 16 запусков и восемь сравнений дополнительной серии прошли.

| Операция, 100 POU | n / executable | Baseline median, ms | Candidate median, ms | Изменение median |
|---|---:|---:|---:|---:|
| firstExport | 8 | 11.494 | 9.895 | -13.91% |
| incrementalExport | 24 | 4.179 | 3.963 | -5.17% |
| oneSourceEditExport | 8 | 7.511 | 7.311 | -2.67% |

Эти две серии следует читать совместно; они показывают вариативность небольших операций на данном host, а не разрешают выбирать лучший sample или переносить проценты на Windows.

## Проверки корректности

Локально выполнены:

- Rust release workspace: 185 passed, 0 failed; два real-Trust теста были отдельно ignored в общем запуске.
- Отдельный real-Trust release run: 2 passed, включая rename/delete, pinned caller invalidation, свежую проекцию и logical workspace aliases.
- Clippy release, workspace/all targets, `-D warnings`: passed; rustfmt и `git diff --check`: passed.
- Python acceptance probes: 34 passed, четыре Windows-only tests skipped. Это не заявление об исполнении Windows здесь.
- [Полный локальный product verifier](evidence/parallel-integration/product-linux.json): 634 passed, 0 failed, с реальным pinned Trust и независимым историческим Bun executable.
- Независимый review истории merge и production patch: блокирующих замечаний нет.

Новые regressions проверяют 40-file cold no-op без LSP, same-size/same-mtime edit, dirty-version retry, атомарный rollback analyzer config при SQL failure и cancellation, bounded cached/uncached/mixed rendering, manual edit после preflight и изменённый/повреждённый manifest. Прежние crash checkpoints остаются обязательными.

CI выполняет полную прежнюю Windows/Linux acceptance matrix и дополнительно собирает фиксированный native baseline `50f94c8` для этого же парного benchmark. Отчёт `native-incremental-benchmark.json` включается в artifacts каждой платформы. Timing не является pass/fail threshold; correctness checks обязательны.

## Границы результата

Полный no-op всё ещё сканирует и читает source files. Новый каталог устраняет N DB roundtrips, но не делает scan операцией O(changed files). Реальная смена анализатора обновляет O(N) dirty flags, теперь в одной transaction. Экспорт всё ещё проверяет source и target hashes, получает согласованный DB snapshot, записывает `_index.md`, journal, manifest и compatible cache. Полный manifest по-прежнему публикуется для каждого ограниченного batch; его стоимость не объявляется O(delta).

Числа относятся к зафиксированному Linux host/filesystem и synthetic corpus. Они не доказывают устранение всей прежней регрессии Rust против Bun на Windows и не задают SLA для промышленного проекта. Новые Windows measurements должны оцениваться по их собственному CI report, без переноса Linux процентов.

## Воспроизведение

```bash
python scripts/measure-native-incremental.py \
  --baseline /absolute/path/to/baseline-native \
  --candidate /absolute/path/to/candidate-native \
  --baseline-ref 50f94c89a457f402f42741fcb023e9ba95e9f656 \
  --candidate-ref <measured-source-ref> \
  --sizes 100,1000 --pairs 3 --samples 7 \
  --evidence /absolute/path/to/native-incremental.json
```

Бинарники должны быть собраны с закреплёнными toolchain/lockfile в одинаковом profile. Скрипт сохраняет partial report при ошибке и не превращает timeout, cleanup failure или незавершённое сравнение в успешный результат.
