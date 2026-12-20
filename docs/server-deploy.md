# Выделенный сервер MyWork

Если у вас сервер с Ubuntu Server 24.04 LTS x86_64 и постоянным IPv4, в том числе с работающими сайтами, воспользуйтесь [автоматической установкой из MyWork](server-vps.md). Ниже описана ручная настройка.

Для одной мастерской нужны отдельная база PostgreSQL и одна папка данных сервера. В базе хранятся записи, в папке — вложения. Рабочие места подключаются к MyWork по HTTPS. Строку подключения к PostgreSQL храните только на сервере.

Выберите один вариант установки. Если переносите существующую мастерскую, до первого запуска [перенесите SQLite](server-transfer.md) или [импортируйте MyWork 2](server-import.md) в новую базу и пустую папку. Первого администратора создавайте только при отсутствии пользователей.

<a id="готовые-архивы-010"></a>
<a id="готовые-архивы-015"></a>
<a id="готовые-архивы-023"></a>

## Готовые архивы

На [странице последнего выпуска](https://github.com/Scryptor/MyWork2/releases/latest) выберите один из файлов `10`–`13` для выделенного сервера. Для работы в режиме хоста достаточно обычной программы. **Версии сервера и рабочих мест должны совпадать.** Сначала обновите сервер, затем рабочие места.

Перед обновлением сохраните копию базы, вложений и конфигурации, остановите службу и замените программу и интерфейс вместе. Сохраните прежние параметры подключения, каталог данных и настройки прокси.

Из архива для Windows x64, Linux x64 или macOS Apple Silicon распакуйте вместе исполняемый файл, папку `ui` и инструкцию `README.md`. В Windows дополнительно установите WinSW.

Файл `13` содержит образ Docker для Linux x64. Возьмите файлы Compose и скрипты из тега того же выпуска. Поместите архив образа в корень проекта. В инструкции ниже вместо `build server` загрузите образ и назначьте ему имя, которое использует Compose. Если имя `mywork-server:local` занято другим приложением, согласуйте с администратором отдельное имя до запуска Compose.

Вместо многоточия укажите номер со страницы выпуска без начальной буквы `v`.

```sh
version=…
sudo docker load -i "13-MyWork-Server_${version}_docker_amd64.tar.gz"
sudo docker image tag "mywork-server:$version" mywork-server:local
```

## Docker Compose

Команды выполняет администратор Linux из корня проекта. Понадобятся Docker с Compose v2 и OpenSSL. В [конфигурации Compose](../deploy/compose.yaml) два постоянных тома, один для PostgreSQL 17 и второй для файлов. PostgreSQL доступен только внутри сети Compose. Интерфейс и API слушают на хосте по адресу `127.0.0.1:8080`.

При первой установке создайте два разных пароля. Файлы доступны контейнерам по отдельности, родительская папка доступна только администратору. Не меняйте эти файлы у работающей установки без смены соответствующих паролей в PostgreSQL.

```sh
sudo install -d -m 0700 /etc/mywork
sudo sh -ec '
  set -C
  for key in db_password app_password; do
    openssl rand -hex 32 > /etc/mywork/$key
    chmod 0444 /etc/mywork/$key
  done'
sudo install -d -m 0700 -o 10001 /var/backups/mywork
sudo docker compose -f deploy/compose.yaml build server
sudo docker compose -f deploy/compose.yaml up -d --wait db
```

Скрипт [первого запуска базы](../deploy/create-db.sh) создаёт роль `mywork` без прав администратора PostgreSQL. Пароль администратора базы контейнер MyWork не получает. Для отличного от Москвы часового пояса задайте `MW_TIMEZONE` до первого обращения к базе. Например, используйте `sudo env MW_TIMEZONE=Asia/Novosibirsk docker compose …` при создании администратора.

```sh
sudo docker compose -f deploy/compose.yaml run --rm --no-deps server create-admin --login admin
sudo docker compose -f deploy/compose.yaml up -d server
sudo docker compose -f deploy/compose.yaml logs --tail=50 server
```

Для разовой копии запустите [сценарий копирования](../deploy/backup.sh). Он останавливает работающий сервер, сохраняет базу вместе с файлами и запускает сервер даже при ошибке создания копии. Остановленный вручную сервер останется выключенным. Для ежедневного запуска добавьте команду в системное расписание, например в `/etc/cron.d/mywork`. Замените `/opt/MyWork2` на путь к исходникам. Каталог и файлы, которые запускаются от имени root, должны принадлежать администратору.

```sh
sudo env MW_COMPOSE_FILE="$PWD/deploy/compose.yaml" sh deploy/backup.sh compose
```

```cron
0 3 * * * root MW_COMPOSE_FILE=/opt/MyWork2/deploy/compose.yaml /opt/MyWork2/deploy/backup.sh compose
```

## Linux с systemd

Установите PostgreSQL 17 с клиентскими утилитами. Создайте отдельного владельца базы без прав администратора. Для сборки нужны Rust из `rust-toolchain.toml` и Node.js 22.17 или новее. Если сервер и интерфейс уже собраны для нужной архитектуры, начните с их установки.

```sh
cargo build --locked --release -p mw-server
(cd apps/ui && npm ci && npm run build)
sudo useradd --system --user-group --home-dir /var/lib/mywork mywork
sudo install -d -o mywork -g mywork -m 0700 /var/lib/mywork /var/backups/mywork
sudo install -d -o root -g mywork -m 0750 /etc/mywork
sudo install -d -m 0755 /opt/mywork/ui
sudo install -m 0755 target/release/mw-server /usr/local/bin/
sudo cp -R apps/ui/build/. /opt/mywork/ui/
sudo install -m 0755 deploy/backup.sh /opt/mywork/
sudo install -m 0644 deploy/mywork.service deploy/mywork-backup.service deploy/mywork-backup.timer /etc/systemd/system/
sudo -u postgres createuser --pwprompt mywork
sudo -u postgres createdb -O mywork mywork
```

Создайте `/etc/mywork/server.env` с правами `0640` и владельцем `root:mywork`. В файле `/etc/mywork/pgpass.conf` с правами `0600` и владельцем `mywork` сохраните строку `127.0.0.1:5432:mywork:mywork:ПАРОЛЬ`, подставив пароль из `createuser`. Экранируйте двоеточие и обратную косую черту обратной косой чертой.

```ini
MW_DATABASE_URL=postgres://mywork@127.0.0.1:5432/mywork
PGPASSFILE=/etc/mywork/pgpass.conf
MW_DATA_DIR=/var/lib/mywork
MW_TIMEZONE=Europe/Moscow
```

Убедитесь, что папка интерфейса доступна службе для чтения. После создания администратора включите [службу](../deploy/mywork.service) и [таймер](../deploy/mywork-backup.timer). Первая проверочная копия кратковременно прервёт работу сервера.

```sh
sudo -u mywork sh -c 'set -a; . /etc/mywork/server.env; exec /usr/local/bin/mw-server create-admin --login admin'
sudo systemctl daemon-reload
sudo systemctl enable --now mywork.service
sudo systemctl start mywork-backup.service
sudo journalctl -u mywork-backup.service -n 30
sudo systemctl enable --now mywork-backup.timer
sudo systemctl list-timers mywork-backup.timer
```

Копия создаётся ежедневно в 03:00 по времени сервера. Пропущенный запуск таймер выполнит после включения компьютера. Сервис копирования ожидает работающий сервер и не запускает его сам при плановой остановке.

## Windows

[Пример конфигурации WinSW](../deploy/windows/MyWork.xml) рассчитан на отдельную установку оболочки службы. Поместите `MyWork.xml`, исполняемый файл WinSW под именем `MyWork.exe`, `mw-server.exe` и папку собранного интерфейса `ui` в каталог программы. Выдайте `LocalService` право чтения программы и файла `C:\ProgramData\MyWork\pgpass.conf`, а также право записи в подкаталоги `data` и `logs`. Остальным пользователям доступ к файлу пароля и данным закройте. Настройте роль и пустую базу PostgreSQL, как для Linux. Укажите в `pgpass.conf` тот же формат подключения.

Создайте администратора командой `mw-server.exe create-admin --login admin` в сеансе с переменными из XML. Из терминала администратора запустите `.\MyWork.exe install` и `.\MyWork.exe start`. Для расписания в планировщике Windows создайте задание под отдельной учётной записью с доступом к данным и правом остановки и запуска службы. Поместите [скрипт копирования](../deploy/windows/backup.ps1) рядом с XML и укажите в задании команду PowerShell 7 `pwsh.exe -NoProfile -File "C:\Program Files\MyWork\backup.ps1" -Folder "D:\MyWorkBackups"`. Подставьте ваши пути, создайте закрытый каталог копий. Скрипт берёт параметры подключения из XML, останавливает работающую службу и снова запускает её после копирования. Добавьте папку клиентских утилит PostgreSQL в `PATH` задания.

## Подключение рабочих мест

Поставьте перед сервером обратный прокси с сертификатом мастерской. Направьте запросы с HTTPS на `http://127.0.0.1:8080`. Включите передачу WebSocket и задайте подходящий предел размера запроса для файлов. Прокси должен устанавливать `X-Forwarded-For` по адресу клиента, отбрасывая переданное извне значение. В службах уже указан параметр `--trusted-proxy 127.0.0.1`. В Docker по умолчанию сервер видит адрес шлюза. Для раздельного учёта попыток входа укажите IP доверенного прокси внутри сети контейнера через `command: ["--trusted-proxy", "IP", "serve"]` в настройках сервиса `server`.

Откройте адрес сервера в браузере и войдите под своей учётной записью. Чтобы подключить настольную программу к уже установленному серверу, пройдите следующие шаги.

1. Откройте «Настройки → Сеть → Этот компьютер» или «Подключиться к серверу» при первом запуске.
2. Нажмите «Вставить ссылку или IP-адрес», введите полный адрес HTTPS в поле «Адрес сервера» и нажмите «Проверить адрес».
3. Для сервера, установленного вручную, выберите «Подключиться по длинному коду», если появилось поле для шести цифр. Сверьте код сертификата с администратором. Только при полном совпадении нажмите «Код совпадает, подключиться».
4. После перезапуска войдите под своим именем. Проверьте заказ, фото и печать с рабочего места. Для клиентов по желанию настройте [страницу статуса заказа](server-status.md).

## Проверка и восстановление

**Папки заказов сохраняются только по запросу.** По умолчанию в ручную и ежедневную копии входят база, фото и обычные вложения. Программа пропускает целиком дерево `attachments/workfiles`, где лежат папки клиентов с подпапками заказов. Чтобы включить их в одну копию, добавьте `--include-workfiles` к команде `mw-server pg-backup ПАПКА`, `mw-server backup` для SQLite или к вызову `sh deploy/backup.sh compose` либо `sh deploy/backup.sh systemd`. В скрипте Windows используйте `-IncludeWorkfiles`. Перед копированием дождитесь завершения загрузок и сохраните изменения в редакторах файлов.

При восстановлении PostgreSQL в новую папку из обычной копии верните `attachments/workfiles` отдельно из исходной установки. При восстановлении SQLite на месте обычная копия сохраняет текущие папки заказов. При выборе полной копии прежние папки останутся в страховочной копии «Перед восстановлением».

Команда `mw-server pg-backup ПАПКА` требует остановленного сервера и существующую папку вне данных. В ней появится подкаталог `pg-…` с дампом `mywork.dump`, папкой `attachments` и контрольными суммами SHA-256 в `mywork-postgres.json`. Сервер проверяет оригиналы вложений по базе. В копию не входят активные сеансы, временные файлы черновиков, шрифты сервера, настройки службы и пароли подключения. Сохраните конфигурацию и дополнительные шрифты отдельно.

Если в папке данных нет оригинала вложения или изменился его размер, программа сохраняет дамп и доступные файлы. Команда печатает путь к копии, сообщает о недостающих вложениях и завершается с ошибкой. Первые 20 номеров видны в сообщении, полный список находится в `missing-attachments.txt` рядом с дампом. Такую копию можно восстановить с предупреждением. Сохраните прежние полные копии, пока не вернёте отсутствующие файлы.

Выделите отдельное хранилище для каждой установки. В разных контейнерах Docker пути к данным и адреса базы могут совпасть. При следующем запуске утилита удалит только прерванные копии `.partial-…` с отметкой этой установки. Старые папки без отметки остаются на диске.

Для копирования и восстановления нужны `pg_dump` и `pg_restore` в пути поиска. Используйте версию PostgreSQL своего сервера. Восстанавливайте только собственные доверенные копии. Дамп содержит данные клиентов и может содержать исполняемые команды SQL. Храните копии на отдельном защищённом носителе, следите за свободным местом и периодически проверяйте восстановление. Скрипты не удаляют старые копии.

**Восстанавливайте в новую пустую базу и новую папку.** Исходная установка остаётся доступной для возврата. На Linux с systemd создайте новую базу `mywork_restored` и добавьте для неё строку в `pgpass.conf`. Замените `pg-…` именем нужной копии.

```sh
sudo -u postgres createdb -O mywork mywork_restored
sudo install -d -o mywork -g mywork -m 0700 /var/lib/mywork-restored
sudo -u mywork env PGPASSFILE=/etc/mywork/pgpass.conf \
  MW_DATABASE_URL=postgres://mywork@127.0.0.1:5432/mywork_restored \
  MW_DATA_DIR=/var/lib/mywork-restored \
  /usr/local/bin/mw-server pg-restore /var/backups/mywork/pg-…
```

После успеха остановите службу, укажите новые `MW_DATABASE_URL` и `MW_DATA_DIR` в `server.env`. Добавьте в секцию `[Service]` через `systemctl edit mywork.service` строку `ReadWritePaths=/var/lib/mywork-restored`. Перечитайте конфигурацию и запустите службу. Сохраните прежние значения до проверки заказов и файлов.

В Docker для проверки создайте отдельный проект с новыми томами. Не запускайте сервер этого проекта до завершения восстановления.

```sh
sudo docker compose -p mywork-restore -f deploy/compose.yaml up -d --wait db
sudo docker compose -p mywork-restore -f deploy/compose.yaml run --rm --no-deps \
  -v /var/backups/mywork:/backup:ro server pg-restore /backup/pg-…
sudo env MW_PORT=8081 docker compose -p mywork-restore -f deploy/compose.yaml up -d server
```

Проверьте результат на порту 8081. При постоянном переключении измените адрес у прокси и укажите имя нового проекта через `COMPOSE_PROJECT_NAME` в расписании копирования. Если восстановление прервалось, сохраните вывод команды и используйте для повтора другую пустую базу и папку. После восстановления сотрудникам потребуется войти заново.

## Проверки для разработчика

Из корня репозитория запустите проверки конфигурации и обработки ошибок остановки и повторного запуска службы. Для проверки конфигурации нужен Compose v2. Шаблон Windows проверяется по XML и тексту скрипта, живую службу проверяйте на Windows.

```sh
python3 -I -B deploy/tests/vps.py
sh deploy/tests/config.sh
sh deploy/tests/backup.sh
python3 deploy/tests/windows.py
```

Команда `sh deploy/tests/context.sh` проверяет, какие файлы получает Docker. Команда `sh deploy/tests/compose.sh` собирает образ, открывает API и интерфейс, делает копию и восстанавливает её во втором временном проекте. Нужны Docker с Compose, поддерживающим `!override`, OpenSSL и curl. Для отдельной проверки ошибок копирования и восстановления выполните `sh deploy/tests/postgres.sh` после `cargo build -p mw-server`, добавив `pg_dump` и `pg_restore` в `PATH`. Скрипты создают временные тестовые ресурсы.
