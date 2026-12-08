# CPU и аллокации: воспроизводимая оптимизация Rust

Дата: 8 декабря 2026 года.

Исходная реализация: `3df5bd845e539e686307e9dd06feb7f8a051226e`, уже содержащая объединённую параллельную разработку и инкрементальные оптимизации PR №9. История предыдущих измерений остаётся в [отчёте интеграции](PARALLEL-INTEGRATION-PERFORMANCE.md).

## Изменённые механизмы

| Участок | Прежняя работа | Новая работа |
|---|---|---|
| Маскирование ST | Полный `Vec<u16>`, его копия, выходная строка, сбор комментариев для каждого режима | Проход по UTF-8 bytes; заимствование неизменённых участков; материализация только запрошенного результата |
| Разделители текста | Посимвольный поиск | Закреплённый `memchr 2.8.4`: поиск LF, границ строк и комментариев, разделителя LSP header |
| Вызовы | `Vec<u16>` на каждую строку; временные uppercase-строки имён | Срезы исходной строки; накопление UTF-16 координат; ASCII-сравнение без промежуточного `String` |
| Объявления | Временные uppercase и `END_{kind}`; имена до подтверждения декларации | Сравнение заимствованных префиксов; выделение имён только после успешного разбора |
| Индекс строк | Постепенный рост `Vec` | SIMD-поиск LF и `Vec` нужной ёмкости; ASCII-префиксы без посимвольного UTF-16 прохода |
| Глубина графа | Строковые цели в отдельных списках, повторный hashing ID, клонирование ID очереди | Однократное преобразование ID в числовые индексы; плотный `Vec<Node>`, общий массив смежности и `Vec` очереди |
| Поиск | Owned поля отвергнутых строк; `Vec<char>` на имя | Заимствование SQLite text до принятия строки; Unicode wildcard по срезам; `%literal%` через поиск подстроки |
| Расширенный поиск | `HashSet<String>` принятых POU | Один переиспользуемый ID: существующий SQL order группирует строки одной POU |
| LSP encode | Новый буфер каждого кадра; точное перевыделение на мелкие записи Serde; heap-строка header | Повторно используемый `Vec`, геометрический рост в пределах body limit; header в локальном массиве |

SIMD предоставляется безопасным API `memchr` с подходящей для процессора реализацией. Требования к ISA поставляемого приложения не повышены; `target-cpu=native`, nightly и собственный `unsafe` не добавлены. Улучшение локальности графа следует из расположения числовых данных; аппаратные branch/cache miss counters в этом отчёте не измеряются.

Публичные API, extraction version, UTF-16 координаты, порядок выдачи, ограничения кадров, отмена и SQLite read snapshots сохранены. Повторно используемый LSP buffer сохраняет достигнутую ёмкость до закрытия codec; рост ограничен настроенным body limit, по умолчанию 8 MiB. Это обмен удерживаемой памяти на меньший поток выделений, а не утверждение о снижении RSS.

## Метод измерения

Один [Rust example](../crates/stgraph-app/examples/perf_hotpaths.rs) собирается против двух независимых реализаций. [Подготовка baseline](../scripts/prepare-hotpath-baseline.py) переносит одинаковые Cargo manifests, lockfile и example на фиксированный commit, проверяя неизменность исторических Rust-исходников. Сравнивается код с единым графом зависимостей; это не замена прежнего release artifact.

[Runner](../scripts/measure-rust-hotpaths.py) чередует AB/BA порядок процессов. Подготовка синтетического корпуса, создание и заполнение SQLite, прогрев и хеширование результатов исключены из измеряемого окна. Операция и освобождение её возвращённого значения включены. В LSP encode включён одинаковый `Message::clone`; codec и destination buffer используются повторно.

Время измеряется обычной release-сборкой. Другая сборка с feature `allocation-metrics` и dev-only DHAT 0.3.3 считает запросы Rust global allocator на всех потоках, включая поток владельца SQLite. Время под профилировщиком не публикуется как время приложения.

`rustAllocationCalls` включает allocation и reallocation requests. `rustAllocatedBytes` суммирует запрошенные размеры; realloc учитывает полный новый размер. Это поток запросов памяти, не пик использования. C-аллокатор SQLite, metadata системного аллокатора, RSS, setup и уже удерживаемые буферы в эти числа не входят.

Для каждого case/size проверяется равенство input и output SHA-256 между обеими реализациями, профилями и повторами. p95 — nearest-rank для средних значений пачек операций, выводится только при n ≥ 20. Это не p95 пользовательского запроса или SLA.

## Постоянный контроль

Linux и Windows CI собирают отдельные timing/allocation executables и сохраняют `hotpath-benchmark.json` вместе с другими acceptance artifacts. Все 19 нагрузок запускаются на фиксированном небольшом корпусе. Ошибка процесса, timeout, неполная серия или несовпадение результатов завершают проверку неуспешно с сохранением доступных данных.

`--max-allocation-regression-percent 0` запрещает рост median обеих метрик аллокаций на каждом case/size относительно указанной исходной реализации. Рост от нулевой baseline также считается ошибкой. Время остаётся наблюдаемой метрикой без нестабильного абсолютного порога на общих runners.

## Воспроизведение

Подготовить независимый checkout фиксированной исходной версии и встроенные UI assets, необходимые для native build. Затем из candidate:

```bash
python scripts/prepare-hotpath-baseline.py \
  --baseline-dir /absolute/path/to/baseline \
  --baseline-ref 3df5bd845e539e686307e9dd06feb7f8a051226e \
  --evidence /absolute/path/to/baseline-overlay.json
```

В каждом checkout собрать пример, сохраняя executable после каждого режима:

```bash
cargo build --release --locked -p stgraph-app --example perf_hotpaths
cargo build --release --locked -p stgraph-app --example perf_hotpaths \
  --features allocation-metrics
```

Второй build заменяет файл `target/release/examples/perf_hotpaths` (`.exe` на Windows); сохранить обычную сборку до него. Для одной серии использовать одинаковый target и release profile.

```bash
python scripts/measure-rust-hotpaths.py \
  --baseline /absolute/path/to/baseline-timing \
  --candidate /absolute/path/to/candidate-timing \
  --baseline-allocations /absolute/path/to/baseline-allocations \
  --candidate-allocations /absolute/path/to/candidate-allocations \
  --baseline-ref 3df5bd845e539e686307e9dd06feb7f8a051226e \
  --candidate-ref <measured-source-ref> \
  --pairs 4 --samples 10 --iterations 4 \
  --text-sizes 102400,1048576 --graph-sizes 1000,5000 \
  --frame-sizes 65536 --header-sizes 4096 \
  --max-allocation-regression-percent 0 \
  --evidence /absolute/path/to/hotpaths.json
```

Для сравнения полного MCP пути индексации и экспорта использовать отдельный `scripts/measure-native-incremental.py`. Результаты CPU-нагрузок не означают такого же ускорения полного запроса с диском и Trust LSP.
