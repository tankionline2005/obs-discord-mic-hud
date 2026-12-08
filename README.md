# OBS + Discord Mic HUD

**[English version below](#english)**

Маленький оверлей для Windows, который всегда показывает, **выключен ли ваш микрофон в Discord и в OBS**. Полезен во время игр и стримов: больше не нужно гадать, слышат ли вас зрители или собеседники.

- 🟢 **зелёный** — микрофон включён, звук может передаваться;
- 🔴 **красный** — микрофон выключен;
- 🟡 **жёлтый** — Push-to-Talk (звук идёт только по кнопке) или требуется действие (авторизация, пароль, источник не найден);
- ⚪ **серый** — состояние недоступно: приложение не запущено или связь потеряна.

Если микрофон включён хотя бы в одном приложении, оверлей подсвечивается рамкой. Если Discord и OBS расходятся (в одном звук идёт, в другом нет), рамка мигает.

Работает только через официальные механизмы: локальный Discord RPC с OAuth2-авторизацией и OBS WebSocket. **Без ботов, без токенов пользователя, без внедрения в Discord.**

---

## Быстрый старт

### 1. Скачайте программу

Откройте страницу [**Releases**](https://github.com/tankionline2005/obs-discord-mic-hud/releases/latest) и скачайте файл `obs-discord-mic-hud-…-windows-x64.exe`. Установка не нужна: это один файл, положите его в любую папку и запустите.

> **Windows SmartScreen** может предупредить, что приложение неизвестное: exe не подписан платным сертификатом. Нажмите **«Подробнее» → «Выполнить в любом случае»**. Если хотите проверить файл, рядом лежит контрольная сумма `.sha256`, а исходники открыты в этом репозитории.

После запуска появится оверлей в левом верхнем углу и значок микрофона в трее (возле часов). При первом запуске сразу откроются настройки.

### 2. Подключите OBS (1 минута)

1. В OBS откройте **Инструменты → Настройки сервера WebSocket**.
2. Включите **«Включить сервер WebSocket»**.
3. Нажмите **«Показать сведения о подключении»** и скопируйте пароль.
4. В настройках Mic HUD на вкладке **OBS** вставьте пароль и нажмите **«Сохранить»**.
5. Источник по умолчанию — **Mic/Aux** из настроек звука OBS. Другой источник можно выбрать в списке «Источник микрофона».

Требуется **OBS 28 или новее** (в нём уже встроен obs-websocket v5).

### 3. Подключите Discord (3 минуты, один раз)

Discord отдаёт состояние микрофона только приложениям, которые вы зарегистрировали сами. Поэтому нужно создать **своё Discord Application**. Это бесплатно и делается за пару минут, бот при этом не создаётся.

1. Откройте [Discord Developer Portal](https://discord.com/developers/applications) и нажмите **New Application**. Назовите как угодно, например `Mic HUD`.
2. Слева выберите **OAuth2**:
   - скопируйте **Client ID**;
   - нажмите **Reset Secret** и скопируйте **Client Secret** (он показывается один раз);
   - в разделе **Redirects** нажмите **Add Redirect**, введите `http://localhost` и сохраните изменения.
3. Слева выберите **App Testers**, добавьте **свой же аккаунт** и подтвердите приглашение из письма на почте. Шаг выглядит лишним, ведь вы владелец приложения, но без него Discord иногда отказывает в доступе к голосу (ошибка `5000: OAuth2 Error` после нажатия «Authorise»). Проще сделать его сразу.
4. В настройках Mic HUD на вкладке **Discord**:
   - вставьте Client ID и нажмите **«Применить»**;
   - вставьте Client Secret и нажмите **«Сохранить»**;
   - нажмите **«Авторизовать в Discord»**.
5. В Discord появится окно с запросом доступа. Нажмите **«Авторизовать»**.

Готово. Повторно авторизоваться не нужно: токен хранится в Windows и обновляется автоматически.

> **Важно:** Client Secret — это пароль вашего приложения. Не публикуйте его и не отправляйте в чаты. Если он утёк, нажмите **Reset Secret** в Developer Portal и сохраните новый в Mic HUD.

Если оверлеем будет пользоваться кто-то ещё с **вашим** приложением, добавьте его в Developer Portal → **App Testers** (до 50 человек). Либо пусть создаст своё приложение, это проще.


### Если авторизация в Discord не проходит

**«Нет доступа… Discord 5000: OAuth2 Error» после нажатия «Authorise».** Окно подтверждения Discord показывает любому аккаунту. А право `rpc.voice.read` он проверяет уже после нажатия кнопки и выдаёт его только **владельцу приложения и его тестерам**. Что делать:

1. **Добавьте свой же аккаунт в App Testers.** Developer Portal → ваше приложение → **App Testers** → добавьте аккаунт, которым вошли в программу Discord, и **подтвердите приглашение** из письма на почте. Это помогает, даже если вы владелец приложения и в Discord, и в Developer Portal открыт один и тот же аккаунт: на практике Discord иногда не выдаёт доступ владельцу, пока тот не добавлен в тестеры. Официально Discord это не объясняет.
2. **Проверьте аккаунт.** Текст ошибки называет аккаунт, который сейчас открыт в программе Discord. Приложение должно быть создано этим же аккаунтом, или этот аккаунт должен быть в App Testers. Частая ошибка: в браузере вход выполнен в другой аккаунт, а не тот, что в программе.
3. **Приложение создано внутри Team?** Тогда тоже добавьте себя в App Testers, как в пункте 1.
4. После исправления нажмите в Mic HUD **«Авторизовать в Discord»** ещё раз.

Точный ответ Discord виден на вкладке **Диагностика** и в логе: **Диагностика → Открыть папку логов**, строка `AUTHORIZE не удался`.

**«Не удалось получить токен».** Проверьте Client Secret: после **Reset Secret** старый перестаёт работать, сохраните новый. Проверьте также, что в OAuth2 → Redirects есть `http://localhost`.
---

## Управление

**Значок в трее:**
- левый клик — открыть настройки;
- правый клик — меню: показать или скрыть оверлей, сквозной режим, настройки, выход.

**Перемещение и размер.** Пока сквозной режим выключен, оверлей можно перетаскивать мышью, а потянув за правый нижний угол — менять размер. Когда расположили, включите **сквозной режим**: оверлей перестанет перехватывать клики, и игра будет получать их как обычно.

**Мут кликом.** Клик по круглому значку микрофона в строке Discord или OBS включает или выключает микрофон в этом приложении. Это работает и в сквозном режиме: окно ловит клик, только когда курсор над значком, а всё остальное по-прежнему проходит насквозь. Для Discord нужно дополнительное право `rpc.voice.write`: если вы авторизовались в версии до 0.1.2, нажмите «Авторизовать в Discord» ещё раз, иначе при клике оверлей подскажет это сам. Функцию можно выключить в настройках («Включать/выключать микрофон кликом по значку»), тогда это право не запрашивается.

**Кнопка звука Discord (наушники).** Включена по умолчанию (отключается в настройках оверлея) и работает так же, как в Discord: выключает звук вместе с микрофоном, а при включении звука возвращает микрофон в то состояние, в котором он был до этого. Клик по микрофону при выключенном звуке включает и звук, и микрофон.

**Расположение значков.** Значки-кнопки можно поставить слева или справа от логотипа приложения.

**Минималистичный вид.** Снимите галочки «Показывать текст состояния» и «Показывать итоговую строку»: останутся только цветные значки и логотипы.

Положение, размер и все настройки сохраняются между запусками. Если монитор отключили или сменили разрешение и оверлей оказался за пределами экрана, он сам вернётся на основной монитор.

### Настройки

| Вкладка | Что можно настроить |
|---|---|
| **Общие** | язык (русский / English), запуск вместе с Windows, частота проверки соединения, через сколько секунд после обрыва показывать «Недоступно» |
| **Оверлей** | показывать или скрыть оверлей и строки Discord / OBS / итог, текст состояния, мут кликом по значку, кнопка звука Discord, значки слева или справа от логотипа, поверх всех окон, сквозное окно, **скрытие из захвата экрана**, подсветка конфликта (с пульсацией или ровная), размер, прозрачность, цвета |
| **Discord** | вкл/выкл, Client ID, Client Secret, авторизация, сброс авторизации, проверка подключения, автопереподключение |
| **OBS** | вкл/выкл, адрес и порт, пароль, версия протокола, выбор источника, проверка подключения, автопереподключение |
| **Диагностика** | подробное состояние подключений, версии, последние ошибки, папки логов и настроек |
| **GitHub** | не вкладка, а ссылка: открывает страницу проекта в браузере |

**Скрытие из захвата экрана** включено по умолчанию. Вы видите оверлей на мониторе, а OBS, демонстрация экрана в Discord и скриншоты — нет. Используется штатный механизм Windows `WDA_EXCLUDEFROMCAPTURE` (Windows 10 версии 2004 и новее).

---

## Что показывает оверлей

| Discord | Значение |
|---|---|
| Микрофон ВКЛ | вы в голосовом канале, микрофон не выключен, режим «голосовая активация» |
| Push-to-Talk | вы в голосовом канале, режим «по нажатию клавиши» |
| Выключен | включён self-mute |
| Выкл (звук выкл) | включено «Отключить звук» (deafen): микрофон тоже выключен |
| Заглушён сервером | вас заглушил модератор (или вы слушатель на трибуне) |
| Не в голосе | вы не в голосовом канале и не в звонке. Цвет значка показывает состояние self-mute |
| Нужна авторизация | нажмите «Авторизовать в Discord» в настройках |
| Нет доступа | Discord не выдал нужное право (см. «Ограничения») |
| Не запущен / Связь потеряна / Недоступно | Discord закрыт или не отвечает |

| OBS | Значение |
|---|---|
| Микрофон ВКЛ | источник не замьючен и участвует в выводе |
| Выключен | источник замьючен |
| Источник неактивен | источник не участвует в текущем выводе (например, он в неактивной сцене) |
| Источник не найден | выбранного источника нет в OBS (удалён или сменили коллекцию сцен) |
| Нет доступа | неверный или не указан пароль WebSocket |
| Несовместимая версия | старый OBS (до 28) или obs-websocket v4 |
| Не запущен / Связь потеряна / Недоступно | OBS закрыт, сервер WebSocket выключен или не отвечает |

Тишина в микрофоне **не считается** выключенным микрофоном: оверлей смотрит только на mute, а не на уровень звука.

---

## Разрешения и приватность

- **Права администратора не нужны.**
- **Discord:** только локальное подключение к клиенту Discord через `\\.\pipe\discord-ipc-N`. Запрашиваются минимальные OAuth2-права: `rpc` (подключение к локальному RPC), `rpc.voice.read` (чтение голосовых настроек и состояния) и, только если включён мут кликом, `rpc.voice.write` (им программа меняет лишь «микрофон выкл/вкл» и «звук выкл/вкл» по вашему клику). Ничего другого в Discord программа не меняет.
- **Сетевые запросы наружу:** только к `https://discord.com/api/oauth2/token`, официальному адресу Discord. Он нужен, чтобы обменять код авторизации на токен (после нажатия «Авторизовать») и обновлять токен примерно раз в неделю. Больше никуда данные не отправляются.
- **OBS:** только WebSocket-подключение к адресу из настроек (по умолчанию `127.0.0.1:4455`).
- **Секреты** (Client Secret, токены Discord, пароль OBS) хранятся в **Диспетчере учётных данных Windows** (зашифрованы системой и привязаны к вашей учётной записи). В файл настроек, логи и диагностику они не попадают. Посмотреть или удалить их можно в «Панель управления → Диспетчер учётных данных → Учётные данные Windows», записи начинаются с `obs-discord-mic-hud/`.
- **Автозапуск:** значение в `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`.
- **Файлы:** настройки в `%APPDATA%\obs-discord-mic-hud\config.toml`, логи в `%APPDATA%\obs-discord-mic-hud\logs\` (хранятся 7 дней).

---

## Известные ограничения

1. **Нужно своё Discord Application.** Discord выдаёт право `rpc.voice.read` только владельцу приложения и его тестерам (до 50), а одобрение для публичных приложений получить практически невозможно. Поэтому каждый пользователь создаёт своё приложение (инструкция выше). Это ограничение Discord, а не программы.
2. **Discord RPC официально в статусе «private beta».** Discord может изменить или закрыть его без предупреждения. Код устроен так, что источник статуса Discord можно заменить другим разрешённым способом, не трогая интерфейс (трейт `StatusSource`).
3. **Push-to-Talk.** Discord не сообщает через RPC, нажата ли клавиша PTT, поэтому режим PTT всегда показывается жёлтым.
4. **Мут модератором** определяется по событиям голосового канала. В личных и групповых звонках серверного мута не бывает.
5. **Полноэкранные игры.** Поверх игр в режиме «эксклюзивный полноэкранный» обычные окна Windows не показываются. Используйте режим «Окно без рамки» / «Borderless».
6. **Скрытие из захвата** работает в Windows 10 версии 2004 и новее. На более старых системах настройка ни на что не влияет.
7. **OBS WebSocket v4** (OBS до версии 28 и старый плагин) не поддерживается. Приложение распознаёт его и пишет «Несовместимая версия».
8. **«Источник неактивен»** определяется через `GetSourceActive`. Глобальные аудиоустройства из настроек звука OBS (Mic/Aux) активны всегда.
9. Для отрисовки используется OpenGL, поэтому оверлей занимает примерно 80 МБ памяти (в основном это драйвер видеокарты). Нагрузка на процессор в простое — доли процента.
10. Exe не подписан, поэтому Windows SmartScreen показывает предупреждение при первом запуске.

---

## Ручная проверка всех состояний

| # | Действие | Ожидаемый результат |
|---|---|---|
| 1 | Запустить Mic HUD при закрытых Discord и OBS | обе строки серые: «Не запущен» |
| 2 | Запустить OBS | OBS: «Микрофон ВКЛ» или «Выключен» за 1–5 с |
| 3 | Замьютить / размьютить Mic/Aux в микшере OBS | строка OBS мгновенно меняет цвет |
| 4 | Ввести неверный пароль OBS | OBS: «Нет доступа» (жёлтый) |
| 5 | Выбрать источник, затем удалить его в OBS | OBS: «Источник не найден» |
| 6 | Добавить микрофон как источник сцены и переключиться на другую сцену | OBS: «Источник неактивен» |
| 7 | Закрыть OBS | сначала «Связь потеряна…», через N секунд — «Недоступно» (серый) |
| 8 | Запустить Discord без авторизации | Discord: «Нужна авторизация» |
| 9 | Авторизовать | Discord: «Не в голосе» |
| 10 | Зайти в голосовой канал | «Микрофон ВКЛ» (зелёный), рамка оверлея подсвечена |
| 11 | Self-mute / deafen в Discord | «Выключен» / «Выкл (звук выкл)» |
| 12 | Переключить режим ввода на Push-to-Talk | «Push-to-Talk» (жёлтый) |
| 13 | Микрофон включён в Discord, выключен в OBS | итог «МИКРОФОН ВКЛЮЧЁН: Discord», рамка мигает (конфликт) |
| 13a | Микрофон включён в обоих приложениях, Discord не в звонке | зелёная рамка, конфликта нет |
| 14 | Выключить везде | итог «Микрофон выключен везде» |
| 15 | Позвонить в личку / групповой звонок | Discord: «Личный звонок» / «Групповой звонок» в настройках, состояние микрофона отображается |
| 16 | Сменить микрофон в настройках Discord | состояние сохраняется, оверлей не «зависает» |
| 17 | Закрыть и снова открыть Discord | «Не запущен» → снова актуальное состояние без перезапуска Mic HUD |
| 18 | Перевести ПК в сон и разбудить | через несколько секунд оба состояния снова актуальны |
| 19 | Начать запись в OBS с «Захватом экрана» | оверлея нет в записи (если включено скрытие из захвата) |
| 20 | Включить сквозной режим и кликнуть по оверлею мимо значков | клик проходит в окно под ним |
| 20a | Кликнуть по значку Discord (в обычном и в сквозном режиме) | мут в Discord переключился, оверлей обновился |
| 20b | Кликнуть по значку OBS | мут источника в микшере OBS переключился |
| 20c | Кликнуть по значку Discord со старой авторизацией (без `rpc.voice.write`) | в строке Discord подсказка «нажмите Авторизовать» |
| 20d | Снять «Показывать текст состояния» | остались только значки и логотипы, окно стало уже |
| 20e | Включить кнопку звука Discord, кликнуть по ней, затем снова | звук и микрофон выключились; затем звук включился, микрофон вернулся в прежнее состояние |
| 20f | При выключенном звуке кликнуть по микрофону Discord | включились и звук, и микрофон |
| 20g | Переключить «Значки-кнопки: справа от логотипа» | значки переместились за логотип |
| 20h | Снять «Пульсация рамки при конфликте» | рамка при конфликте горит ровно |
| 21 | Перетащить оверлей и изменить размер, перезапустить | положение и размер сохранились |
| 22 | Отключить монитор, на котором был оверлей | оверлей переместился на основной монитор |
| 23 | Отозвать доступ: Discord → Настройки → Авторизованные приложения | Discord: «Нужна авторизация» после переподключения |

---

## Сборка из исходников

Нужны [Rust](https://rustup.rs/) (stable, 1.89+) и Visual Studio Build Tools (компонент «Разработка классических приложений на C++»).

```powershell
git clone https://github.com/tankionline2005/obs-discord-mic-hud
cd obs-discord-mic-hud
cargo build --release
```

Готовый файл появится в `target\release\obs-discord-mic-hud.exe`.

Полезные команды:

```powershell
cargo run                                  # отладочная сборка (с консолью и логами)
cargo test                                 # тесты
cargo run --example discord_probe -- <CLIENT_ID>   # консольная проверка Discord RPC
cargo run --example obs_probe              # консольная проверка OBS WebSocket
```

Переменная `MIC_HUD_LOG=debug` включает подробные логи.

### Релиз

Релиз собирает GitHub Actions ([.github/workflows/release.yml](.github/workflows/release.yml)) при пуше тега:

```powershell
git tag v0.1.0
git push origin v0.1.0
```

Через несколько минут на странице Releases появятся exe и контрольная сумма.

---

## Архитектура

```
src/
├── main.rs            точка входа: логи, единственный экземпляр, автозапуск, окно
├── app.rs             менеджер состояния: собирает отчёты адаптеров, итог, трей, окна
├── state.rs           модели состояний (вкл / выкл / PTT / нет связи / нет прав / …) и итог
├── adapters.rs        общий интерфейс источников статуса (StatusSource) и переподключение
├── discord/
│   ├── ipc.rs         транспорт: named pipe discord-ipc-N, кадры opcode+длина+JSON
│   ├── rpc.rs         клиент RPC: рукопожатие, команды с nonce, подписки, PING/PONG
│   ├── oauth.rs       обмен кода на токен и обновление токена (discord.com/api/oauth2/token)
│   └── adapter.rs     адаптер Discord: авторизация, голосовое состояние, heartbeat
├── obs/adapter.rs     адаптер OBS: obs-websocket v5, выбор источника, события, heartbeat
├── overlay.rs         отрисовка оверлея
├── settings.rs        окно настроек
├── tray.rs            значок и меню в трее
├── win.rs             WinAPI: позиция окна, мониторы, стили, автозапуск, мьютекс
├── secrets.rs         Диспетчер учётных данных Windows
├── config.rs          настройки (TOML)
├── i18n.rs            русский / английский
├── logging.rs         логи в файл с ротацией
├── logos.rs           логотипы Discord и OBS в оверлее
└── icon_art.rs        рисунок значка (трей, окно, exe)
assets/                логотипы в PNG 256×256 (встраиваются в exe); исходники в assets/source/
examples/              консольные утилиты для проверки Discord RPC и OBS WebSocket
```

**Стек:** Rust, [egui/eframe](https://github.com/emilk/egui) (OpenGL) для оверлея и настроек, [tokio](https://tokio.rs/), [obws](https://crates.io/crates/obws) для OBS WebSocket v5, [tray-icon](https://crates.io/crates/tray-icon), крейт [windows](https://crates.io/crates/windows) для WinAPI. Клиент Discord RPC свой: готовые крейты не поддерживают голосовые команды.

Каждый адаптер работает как отдельная асинхронная задача. Он получает настройки через `watch`, команды через `mpsc` и публикует отчёт (`Report`) с состоянием. Интерфейс ничего не знает о том, откуда берутся данные, поэтому любой адаптер можно заменить, реализовав трейт `StatusSource`.

**Надёжность:**
- при обрыве связи адаптер переподключается с задержкой 1 → 2 → 4 → 5 с;
- периодический heartbeat (по умолчанию раз в 2 с) замечает «зависшее» соединение, например после сна ПК;
- после обрыва сначала показывается «Связь потеряна…», а через заданное время — «Недоступно», чтобы устаревшее состояние не висело на экране.

---

<a id="english"></a>

# English

A tiny always-on-top overlay for Windows that shows whether your **microphone is muted in Discord and in OBS**.

- 🟢 green: mic is on and audio may be transmitted;
- 🔴 red: mic is muted;
- 🟡 yellow: Push-to-Talk, or action needed (authorization, password, missing source);
- ⚪ grey: state unavailable (app not running / connection lost).

Uses only official mechanisms: the local Discord RPC with OAuth2 and OBS WebSocket. No bots, no user tokens, no client modification.

### Quick start

1. Download `obs-discord-mic-hud-…-windows-x64.exe` from [**Releases**](https://github.com/tankionline2005/obs-discord-mic-hud/releases/latest) and run it. No installation is needed. If SmartScreen warns about an unknown app, click **More info → Run anyway** (the exe is not code-signed).
2. **OBS** (28+): *Tools → WebSocket Server Settings* → enable the server → *Show Connect Info* → copy the password. Paste it on the **OBS** tab in Mic HUD settings and click **Save**.
3. **Discord**: create your own application at the [Discord Developer Portal](https://discord.com/developers/applications) (*New Application*). Under **OAuth2**, copy the **Client ID**, click **Reset Secret** and copy the **Client Secret**, and add `http://localhost` to **Redirects**. Then open **App Testers**, add **your own account** and confirm the invite from the email: it looks redundant for the owner, but without it Discord sometimes refuses voice access. In Mic HUD → **Discord** tab, paste both, then click **Authorize in Discord** and confirm in the Discord popup.

To switch the interface language, go to settings → *General* → *Language*.

Tray icon: left click opens settings. The right-click menu lets you show or hide the overlay, toggle click-through mode, open settings or exit. While click-through is off you can drag the overlay and resize it from the bottom-right corner.

**Click to mute.** Click the round mic icon in the Discord or OBS row to mute or unmute that app. This also works in click-through mode: the window catches the click only while the cursor is over an icon. Discord needs the extra `rpc.voice.write` permission, so if you authorized before v0.1.2, click **Authorize in Discord** again (the overlay tells you if needed). Turn the feature off in settings and that permission is not requested.

**Discord sound button (headphones).** On by default (can be turned off in the overlay settings). It behaves like Discord's own: it deafens together with the mic, and undeafening restores the mic to its previous state. Clicking the mic while deafened turns both back on.

**Icon placement.** Icon buttons can sit left or right of the app logo. The conflict border can pulse or stay steady.

**Minimal look.** Untick *Show status text* and *Show summary line* to keep just the coloured icons and logos.

### Permissions & privacy

No admin rights are needed. Discord is reached only through the local IPC pipe, with OAuth2 scopes `rpc` and `rpc.voice.read`, plus `rpc.voice.write` only when click-to-mute is enabled (used solely to toggle mute/deafen on your click). The only outgoing internet request goes to `https://discord.com/api/oauth2/token`, to exchange and refresh the token. Secrets are stored in Windows Credential Manager and are never written to the settings file or logs. Settings live in `%APPDATA%\obs-discord-mic-hud\`.

### Known limitations

- Discord grants `rpc.voice.read` only to the application owner and up to 50 testers, so each user needs their own Discord application. Discord RPC is officially a "private beta" and may change; the Discord source sits behind a replaceable `StatusSource` adapter.
- **“Discord 5000: OAuth2 Error” after clicking “Authorise”**: add your own account to Developer Portal → App Testers and confirm the email invite, then authorize again. This helps even when you own the application and use the same account everywhere: Discord sometimes refuses the owner until they are a tester. Also make sure the account logged into the Discord app (named in the error message) is the owner or an accepted tester.
- In PTT mode the overlay can't tell whether the key is held, so PTT is always shown in yellow.
- Exclusive fullscreen games hide regular windows; use borderless windowed mode.
- Capture exclusion requires Windows 10 2004+.
- OBS WebSocket v4 (OBS < 28) is not supported.
- Memory use is about 80 MB because of the OpenGL driver; idle CPU use is well below 1%.

### Building

```powershell
cargo build --release
```

This needs Rust 1.89+ and the Visual Studio C++ build tools. Pushing a `v*` tag builds the exe and publishes a GitHub Release.

## License

Code: [MIT](LICENSE).

Discord and OBS logos are trademarks of their respective owners (Discord Inc. and the OBS Project). They are used only to label the corresponding rows in the overlay. / Логотипы Discord и OBS принадлежат их владельцам и используются только как подписи строк в оверлее.
