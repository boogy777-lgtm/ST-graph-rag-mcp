# Переход на нативную Rust-поставку

Продуктовая приёмка Rust завершена на Windows и Linux в [CI 47857442835](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47857442835). В исходниках и поставке отсутствует Bun backend. Этот runbook описывает отдельное переключение рабочей установки; прошедший CI сам по себе его не выполняет.

## Состав поставки

Архивы `st-graph-rag-mcp-<version>-linux-x64.zip` и `st-graph-rag-mcp-<version>-win-x64.zip` содержат готовый сервер и анализатор Trust. Для запуска архива не нужны Bun, Node.js, Python, Cargo или установленный SQLite. Dashboard встроен в сервер; его отдельная сборка на машине пользователя не требуется.

| Файл | Назначение |
|---|---|
| `st-graph-rag-mcp` / `st-graph-rag-mcp.exe` | MCP stdio, HTTP, WebSocket, dashboard и CLI экспорта |
| `trust-lsp` / `trust-lsp.exe` | Анализатор из точного gitlink текущего исходного дерева |
| `BUILD.json` | Commit приложения, revision Trust, toolchain, SHA256 бинарников и UI, профиль системных зависимостей |
| `README.md`, `RUST-CUTOVER.md`, `CHANGELOG.md` | Запуск, переход и история изменений |
| `LICENSE`, `licenses/trust-LICENSE-*` | Лицензии приложения и Trust |

Рядом с архивом публикуются `.sha256` и `.build.json`. Последний повторяет `BUILD.json` внутри архива. Текущий gitlink Trust — `6666e94ca8231ba45d951137b086dabe9f1ab66b`. При сборке используется этот gitlink, без запроса последнего релиза Trust и без обновления submodule на удалённую ветку.

Оба исполняемых файла нужно распаковать в один каталог. При отсутствии явной настройки сервер ищет Trust рядом с собой, затем через `PATH`. Приоритет сохраняется: параметр `lspPath`, переменная `TRUST_LSP_PATH`, сохранённая настройка workspace, соседний бинарник, `PATH`. Старая явно указанная настройка имеет приоритет перед соседним Trust; при переходе проверьте её и при необходимости укажите новый абсолютный путь через `lspPath`.

Linux-поставка использует системную glibc. Её минимальная требуемая версия записана в `nativeDependencies.*.requiredGlibc` файла `BUILD.json`; архив не заявлен как универсальный статический Linux-бинарник. Windows-поставка собирается для MSVC со статическим CRT; проверка архива допускает только системные DLL. Проверка зависимостей выполняется для приложения **и** Trust.

Быстрая проверка после распаковки:

```bash
./st-graph-rag-mcp --version
./st-graph-rag-mcp help
```

В Windows используйте `./st-graph-rag-mcp.exe`. MCP-клиент должен запускать этот файл напрямую с рабочим каталогом проекта. Команда без аргументов запускает `serve`. Сервер использует открытый stdio-канал; закрытие stdin завершает процесс, поэтому `serve` не предназначен для запуска с немедленно закрывающимся pipe.

## Сборка из исходников

Для разработки и упаковки нужны Git, Python 3.11 или новее, Rust/Cargo **1.100.1** из `rust-toolchain.toml`, инструменты нативной сборки платформы и Bun **1.4.5** для frontend. CI закрепляет Python 3.12. Bun используется для сборки и тестов frontend, а также для сравнительной проверки сохранённого baseline; он не входит в runtime поставки.

```bash
python scripts/build-rust.py
python scripts/package-rust.py
```

Первая команда выполняет frozen install и build в `src/ui`, собирает приложение и Trust с `--locked`, проверяет версию сервера и помещает оба бинарника в `bin/`. Она создаёт `artifacts/build-artifacts.json`. Вторая проверяет SHA256 и provenance этих файлов, системные зависимости обоих бинарников и целостность ZIP, затем записывает архив в `dist-release/`.

Полезные варианты:

```bash
python scripts/build-rust.py --debug
python scripts/build-rust.py --release --require-clean
python scripts/build-rust.py --release --skip-ui --target x86_64-unknown-linux-gnu
python scripts/build-rust.py --release --target x86_64-pc-windows-msvc
python scripts/package-rust.py --require-clean --output dist-release
```

`--debug` предназначен для разработки; упаковщик принимает только release build. `--skip-ui` требует уже собранного `src/ui/dist`, проверяет наличие HTML и assets и включает их hashes в manifest. Каждый поддерживаемый target собирается на своей нативной платформе; эти команды не выполняют cross compilation. Для нестандартной установки доступны `--cargo`, `--bun`, `--evidence` у сборщика и `--build-manifest` у упаковщика.

Если submodule отсутствует или пуст, сборщик инициализирует его по записанному gitlink. Если существующий checkout Trust имеет другую revision или локальные изменения, сборка останавливается и сообщает ожидаемую revision. Сборщик не выполняет `reset`, не удаляет изменения и не заменяет такой checkout. Сохраните изменения отдельно и используйте чистый checkout. Для публикуемых архивов CI всегда передаёт `--require-clean`; локальная сборка изменённого дерева помечается `source.dirty: true` и не является подтверждением воспроизводимой release-поставки.

## Переход существующего workspace

Rust сохраняет SQLite schema v5, baseline entity IDs, durable symbolic references и `index_version: 1`. Неизменившийся hash вместе с версией извлечения позволяет пропустить повторный разбор. Переход не требует `reset_graph` или удаления существующей БД. Совместимость проверяется на сохранённой Bun revision `f01737183274778a2845e57c3a7043597e8eb6c4`, включая фактический запуск старого и нового бинарника.

### 1. Остановить запись и сохранить исходное состояние

Завершите MCP-клиенты и старый сервер, дождитесь завершения Trust и фоновой индексации. Убедитесь, что приложение больше не держит файлы БД. Одновременно запускать Bun и Rust для записи в одну БД в этом процессе перехода не следует: lifecycle и очередь мутаций принадлежат конкретному процессу.

Сохраните отдельную копию всего каталога `<workspace>/.code-graph-rag`, исходных `.st`/`.pou` и других индексируемых файлов на согласованной revision, старого бинарника, параметров MCP/LSP и прежнего Obsidian vault. Копия всего каталога после закрытия процесса сохраняет также `-wal`/`-shm`, если они остались. Копирование одного файла SQLite при работающем writer не является этим runbook. Автоматический upgrade verifier после закрытия владельцев создаёт согласованный backup через SQLite backup API.

Запишите версию старого сервера, текущую revision исходников, путь к БД и число индексированных файлов/сущностей. Сохраняйте backup отдельно от рабочей БД и нового vault до завершения приёмки.

### 2. Проверить копию проекта новым бинарником

Сначала используйте копию workspace с сохранённой БД. Настройте MCP-клиент на новый нативный файл и рабочий каталог этой копии. Проверьте `get_version`, `health`, `search`, `references` и `call_hierarchy` на нескольких известных объектах. Версия контракта Rust — `rust-v1`; новый запрос обхода графа нужно начинать без cursor от предыдущего backend.

Запустите `index` с корректным `lspPath` нового Trust. На неизменённых исходниках и сохранённой версии извлечения ожидаются `indexedFiles: 0` и `skippedFiles`, равное числу обнаруженных уже индексированных файлов. Сверьте факты и диагностику, затем проверьте изменение одного файла и удаление одного файла. При удалении Trust перезапускается; сохранённые references должны корректно разрешаться после изменения набора definitions.

Один входной файл ограничен **4 MiB**. Превышение возвращает явную ошибку resource limit; прежний опубликованный snapshot БД не подменяется частичным разбором. Этот предел и другие согласованные отличия описаны в `docs/RUST-R1-TARGET-CONTRACT.md`. Для больших файлов разделите исходники в самом проекте либо сохраните прежнюю поставку до принятия отдельного решения по лимиту.

Откройте dashboard, проверьте выбранный workspace, index/batch, журнал событий и повторное подключение. Сверяйте конечные результаты операций: bounded telemetry допускает сообщение о gap при отставании клиента, и UI должен обновлять authoritative snapshot. Затем выполните экспорт в **новый отдельный каталог**, как описано ниже.

### 3. Переключить рабочий MCP-клиент

После успешной проверки копии остановите её сервер. Сохраните свежий закрытый backup рабочего проекта, замените в MCP-конфигурации путь сервера и настройку Trust и перезапустите OpenCode/Claude Code. Повторите read-only проверки и unchanged index на рабочем workspace. Старый бинарник, backup БД и прежний vault сохраняйте до окончания согласованного периода наблюдения.

## Перенос Obsidian vault

Rust export использует manifest владения страницами, staging и журнал намерения публикации. Прежний Bun cache не доказывает владение Markdown-файлом. Поэтому существующий vault без manifest не принимается автоматически, даже если basename или содержание страницы совпадают с ожидаемыми. `--full` также не даёт разрешения перезаписать неподтверждённые пользовательские файлы.

Порядок переноса:

1. Сохраните старый vault и закройте его экспортирующий процесс.
2. Выберите новый пустой каталог для Rust export. Это отдельное явное решение о месте публикации, а не переименование чужих файлов.
3. Выполните полный экспорт новой поставкой:

   ```bash
   ./st-graph-rag-mcp export-obsidian /path/to/workspace /path/to/new-vault --full
   ```

4. Откройте новый vault в Obsidian и проверьте index, POU/TYPE pages, YAML, code blocks, вызовы и ссылки на типы. Для отключения диаграмм доступен `--no-mermaid`.
5. Переносите пользовательские заметки из старого vault отдельно, предварительно сверив имена и ссылки. Не заменяйте ими generated pages без осознанного решения о будущей обработке конфликта. Сохраняйте старый vault для отката.
6. После проверки направьте следующие `obsidian_export` или CLI-вызовы в новый каталог. Не создавайте manifest вручную и не копируйте старый cache как способ передать ownership.

Format v2 экранирует YAML и ссылки и закрепляет collision-safe пути в manifest. Для неоднозначных или небезопасных имён путь может отличаться от прежнего basename. Порядок index фиксирован сравнением UTF-16 для воспроизводимости между ОС; он не зависит от системной locale. Export включает прежние metadata/sections, POU kinds и TYPE usages через `USES_TYPE`. При переносе handwritten links сверяйте фактические generated paths.

Incremental export восстанавливает отсутствующую принадлежащую exporter страницу, пропускает неизменённые entity pages и сообщает conflict при их ручном изменении. `_index.md` пишется при каждом новом экспорте: для полностью неизменённого vault ожидаются `filesWritten: 1`, `indexWritten: true`, а entity pages входят в `filesSkipped`. Cache обновляется отдельно и не считается Markdown-страницей. Full export может переписать известную owned page с её текущим observed hash; он не захватывает чужие файлы. Устаревшие страницы автоматически не удаляются.

Если source изменился после индексации, экспорт возвращает `SourceConflict`; сначала обновите индекс. Если source превышает 4 MiB, возвращается `ResourceLimit`. Новые страницы строятся из одного снимка БД и согласованных captured sources, без смешивания старых facts и нового текста.

При прерывании экспорта сохраните vault вместе с manifest, intent, staging и cache. Следующий вызов сначала завершит допустимое восстановление, затем прочитает новый snapshot. Если пользователь успел изменить target, staging потерян либо revision manifest неожиданна, операция возвращает conflict с путями. Сохраните обе версии и разберите конфликт; удаление журнала для принудительного продолжения не является recovery. Проверяется восстановление после завершения процесса, а не обещание атомарности всего vault или любой потери питания. Успешные batches до сбоя могут быть уже опубликованы.

## Откат

Остановите новый сервер и дождитесь освобождения БД и Trust. Сохраните отдельно текущее состояние для разбора, затем восстановите **закрытый baseline backup**, соответствующие ему исходники или их revision, старый бинарник и старые настройки MCP/LSP. Не рассчитывайте на способность старого writer интерпретировать все будущие изменения новой БД. Исходники и SQLite восстанавливаются согласованно; откат одного из них оставит другую версию facts и source hashes.

Запустите прежний сервер и повторите `health`, контрольные query и unchanged index. Возобновляйте экспорт старым сервером в сохранённый прежний vault. Новый vault и его recovery-файлы оставьте отдельно; Bun exporter не должен продолжать управлять Rust manifest.

В CI этот путь проверяется командой:

```bash
python scripts/verify-rust-upgrade.py bin/st-graph-rag-mcp \
  --baseline-binary /path/to/immutable-baseline/bin/st-graph-rag-mcp \
  --trust-lsp bin/trust-lsp \
  --evidence artifacts/upgrade-rollback.json
```

Verifier создаёт реальную Bun v5 БД, закрывает writer, делает backup, проверяет queries/no-op/edit/delete/export под Rust, закрывает Rust, восстанавливает backup и исходники, затем повторяет queries/no-op под исходным Bun. Это проверка конкретной revision и набора fixtures; backup рабочего проекта остаётся частью перехода.

## Приёмка и выпуск

`rust-ci.yml` запускается для Linux и Windows. `ci.yml` использует этот workflow для изменений, `release.yml` — для проверки release artifacts. Проверки включают:

| Gate | Артефакт проверки |
|---|---|
| Cargo fmt, Clippy, unit/integration, crash recovery | `rust-tests.txt` и логи workflow |
| Фактические SQLite VM steps/write counts и cancellation для графовых запросов и relink в debug profile | `store-cost.json` |
| Реальная закреплённая Trust LSP, unchanged/edit/delete | `real-trust-tests.txt` |
| Все MCP tools, HTTP, CLI, export, сравнение baseline | `product-verification.json` |
| Существующая БД, закрытый backup и откат | `upgrade-rollback.json` |
| Парные прогоны index и 20 запусков процесса | `paired-benchmark.json` |
| Framing, shutdown, isolated launch, native dependencies | `framing-contract.json`, `shutdown-contract.json`, `native-package.json` |
| Запуск распакованного архива вне checkout, весь product verifier и соседний Trust без `lspPath`/`PATH` | `extracted-archive.json`, `extracted-archive.product.json` |
| SQLite, Cargo features и происхождение бинарника | `sqlite-profile.json`, `features.txt`, `build-profile.json`, `build-artifacts.json` |
| Unit/frontend и browser против встроенного Rust dashboard | `ui-unit.txt`, Playwright report/test results |

Для сравнения CI отдельно checkout-ит immutable Bun revision `f01737183274778a2845e57c3a7043597e8eb6c4`, выполняет frozen installs и собирает baseline executable. Этот checkout не возвращает Bun backend в production tree и не входит в ZIP. Product verifier получает оба бинарника и одинаковый pinned Trust. Сравнение производительности записывает измерения; произвольный шум CI не подменяет проверку семантической эквивалентности.

Browser suite запускается на Linux и Windows с `STGRAPH_TEST_BINARY` и `STGRAPH_REAL_TRUST_LSP` против встроенного dashboard. CI устанавливает Chromium через Playwright; если загрузка недоступна, допускается уже установленный Chrome, путь и версия которого фиксируются в логе. Отсутствие браузера завершает gate ошибкой, а не переводит его в успешный пропуск. Playwright завершает Windows fixture через принудительную остановку дерева процессов; browser gate проверяет взаимодействие и accessibility. Штатный shutdown приложения/Trust и освобождение Windows handles доказываются отдельными product, shutdown и archive gates.

Manual `workflow_dispatch` сохраняет проверенные архивы и evidence без создания tag или release. Публикация настроена только для явно отправленного `v*` tag после успешных проверок обеих платформ. Само наличие workflow в репозитории не означает выполненный CI, выпущенный релиз или проверку Windows на Linux-машине. Перед выпуском проверьте evidence именно нужного commit и совпадение версии tag с `BUILD.json`.
