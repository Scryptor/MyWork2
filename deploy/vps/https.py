"""Управление HTTPS. Загружается из той же поставки, что и vps.py, с его общими функциями."""
PROXY_IMAGE = "nginx:stable-alpine@sha256:e34b30a4e3653605a212b827a52133b54fb40b187547e5899ecd5f0cbe5f9e90"
LEGACY_SHA256 = "b26f04b6dd2c165f1b8cd75b236de6ad0fc93f05fb05ffb533fbdefdb69b600d"
ENDPOINT = ("ip", "bind", "source", "https_port")
ROUTE = ("public", "proxy", "tls", "tls_port", "ip", "bind", "source", "ca", "container", "step",
         "publication_id", "https_status", "ufw_rule", "https_paused", "https_pause_digest")


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def ipv4(value):
    require(isinstance(value, str), "request")
    try:
        addr = ipaddress.IPv4Address(value)
    except ValueError:
        raise Failure("request") from None
    require(not (addr.is_loopback or addr.is_unspecified or addr.is_multicast or addr.is_reserved
                 or addr.is_link_local), "request")
    return str(addr)


def tls_path(root, name):
    require(re.fullmatch(r"tls-[0-9a-f]{24}", name or ""), "conflict")
    path = root / name
    require(not path.is_symlink() and path.is_dir(), "conflict")
    return path


def verify_ca(folder, expected):
    ca = read(folder / "ca.crt", "certificate").strip()
    try:
        fingerprint = hashlib.sha256(ssl.PEM_cert_to_DER_cert(ca.decode())).hexdigest()
    except ValueError:
        raise Failure("certificate") from None
    require(fingerprint == expected, "certificate")


def classify_rules(text, endpoint, marker):
    """Разбираем только известные формы ufw status verbose в C.UTF-8.

    Неясное правило не даёт разрешения изменить экран. Порядок и комментарии
    соседних правил сохраняются при проверке изменения, без записи их текста.
    """
    if not re.search(r"^Default: (deny|reject) \(incoming\),", text, re.M):
        return "unknown", []
    rows = []
    existing = owned = conflict = False
    bind, source, port = (endpoint[k] for k in ("bind", "source", "https_port"))
    for line in text.splitlines():
        if not rows and not re.match(r"^--\s+------\s+----", line):
            continue
        if not rows:
            rows.append("header")
            continue
        if not line.strip():
            continue
        body, _, comment = line.partition("#")
        fields = re.fullmatch(r"(.+?)\s+(ALLOW|DENY|REJECT|LIMIT)\s+(IN|OUT|FWD)\s+(.+)", body.strip())
        if not fields:
            return "unknown", []
        dst, decision, direction, src = fields.groups()
        row = [dst, decision, direction, src, comment.strip()]
        rows.append(row)
        if direction != "IN" or "(v6)" in body:
            continue
        # У UFW после порта бывают имя профиля (OpenSSH) и интерфейс.
        # Явно другой порт не затрагивает публикацию. Ограничение на
        # интерфейс для нашего порта требует проверки администратором.
        destination = dst.partition(" on ")[0]
        destination = re.sub(r" \([^)]+\)$", "", destination)
        suffix = re.search(r"(?:^| )(\d+)(?:/(tcp|udp))?$", destination)
        if suffix and (int(suffix[1]) != port or suffix[2] == "udp"):
            continue
        if decision != "ALLOW" or dst != destination:
            conflict = True
            continue
        host = destination[:suffix.start()] if suffix else destination
        try:
            covers = src == "Anywhere" or ipaddress.IPv4Network(source).subnet_of(ipaddress.IPv4Network(src))
        except ValueError:
            covers = False
        if not covers or host not in ("", bind, "Anywhere"):
            conflict = True
            continue
        wanted = [f"{bind} {port}/tcp", "ALLOW", "IN", "Anywhere" if source == "0.0.0.0/0"
                  else source.removesuffix("/32")]
        if row[:4] == wanted and marker and row[-1] == marker:
            if owned:
                conflict = True
            owned = True
        else:
            existing = True
    if not rows:
        return "unknown", []
    if marker:
        result = "owned" if owned and not conflict and not existing else "changed"
    else:
        result = "conflict" if conflict else "existing" if existing else "available"
    return result, rows


class Publication:
    def __init__(self, op):
        self.op = op
        self.root = op.root
        self.boot = "mywork-vps-https-" + op.state["install_id"] + ".service"

    @property
    def state(self):
        return self.op.state

    @contextlib.contextmanager
    def stage(self, stage, code, resource, error="proxy"):
        started = time.monotonic()
        name = f"Проверка · {stage}/{code} · {resource}"
        record(f"{name} · начало")
        try:
            yield
            record(f"{name} · выполнено", started=started, success=True)
        except (Failure, OSError) as exc:
            record(f"{name} · {exc}\n" + traceback.format_exc(), True, started)
            detail = getattr(exc, "cause", None)
            if isinstance(exc, OSError):
                record(str(exc), True)
            if str(exc) == "permission":
                code = "denied"
            raise Failure(error, detail or issue(stage, code, resource)) from None

    def backend(self):
        ident, info = self.op.inspect_container("server")
        expected = [dict(HostIp="127.0.0.1", HostPort=str(self.state["api_port"]))]
        if (not info["State"]["Running"]
                or info.get("NetworkSettings", {}).get("Ports", {}).get("8080/tcp") != expected):
            self.op.fail("ownership", "listener", "http", "conflict", self.state["api_port"])
        self.op.api()
        return ident

    def check_legacy(self, route, active=True):
        # Идентичность конфигурации проверяем и после обновления приложения,
        # когда в каталоге текущего выпуска уже лежит шаблон для Docker.
        unit = "nginx.service"
        info = self.op.unit_status(unit)
        override = UNITS / "nginx.service.d/mywork.conf"
        require(info.get("FragmentPath") in ("/usr/lib/systemd/system/nginx.service",
                                            "/lib/systemd/system/nginx.service")
                and info.get("LoadState") == "loaded" and info.get("NeedDaemonReload") == "no"
                and info.get("DropInPaths") == str(override) and not override.parent.is_symlink()
                and set(override.parent.iterdir()) == {override}
                and read(override, "conflict") == self.op.nginx_override(), "conflict")
        tls = tls_path(self.root, route["tls"])
        rendered = read(tls / "proxy.conf", "conflict")
        require(read(self.root / "proxy.conf", "conflict") == rendered, "conflict")
        ip = ipv4(route["ip"])
        port = str(route["tls_port"])
        # Снимок прежнего HTTPS содержит только маршрут. Внутренний порт
        # принадлежит установке и не меняется при переключении прокси.
        backend = "127.0.0.1:" + str(self.state["api_port"])
        template = rendered.decode().replace(str(tls), "@TLS@").replace(ip, "@IP@")
        template = template.replace("listen " + port + " ", "listen @PORT@ ").replace(
            "@IP@:" + port, "@IP@:@PORT@").replace(backend, "127.0.0.1:@API_PORT@")
        require(hashlib.sha256(template.encode()).hexdigest() == LEGACY_SHA256, "conflict")
        require(info.get("ActiveState") in ("active", "inactive")
                and info.get("UnitFileState") in ("enabled", "disabled"), "conflict")
        running = info["ActiveState"] == "active"
        enabled = info["UnitFileState"] == "enabled"
        require(active is None or running == enabled == active, "conflict")
        pid = info.get("MainPID", "")
        if running:
            require(pid.isdigit() and int(pid) > 1, "conflict")
            entries = run("ss", "-lntpH", "sport", "=", ":" + port, error="conflict").decode().splitlines()
            require(len(entries) == 1 and entries[0].split()[3] == "0.0.0.0:" + port
                    and f'"nginx",pid={pid},' in entries[0], "conflict")
        else:
            require(pid == "0", "conflict")
        return running, enabled

    def restore_legacy(self, route, *, resuming=False):
        # После обрыва disable --now или enable --now каждое из двух
        # изменений могло успеть завершиться независимо от другого.
        running, enabled = self.check_legacy(route, active=None)
        folder = tls_path(self.root, route["tls"])
        self.pause_digest(route)
        if not running:
            self.require_free(route["tls_port"])
        if not enabled:
            run("systemctl", "enable", "nginx.service", error="proxy")
            self.backend()
            running, enabled = self.check_legacy(route, active=None)
            require(enabled, "proxy")
            self.pause_digest(route)
            if not running:
                self.require_free(route["tls_port"])
        if not running:
            run("systemctl", "start", "nginx.service", error="proxy")
        self.check_legacy(route)
        if resuming:
            self.end_pause()
        self.op.verify_https(route["ip"], folder / "ca.crt")

    def ensure_manager(self):
        if not self.state.get("management"):
            self.op.check_units(False)
            # Отдельный неизменяемый комплект управления нужен и для базы 0.2.2.
            # Старая папка выпуска остаётся на месте для её пары Compose.
            with tempfile.TemporaryDirectory(dir=self.root) as tmp:
                bundle = Path(tmp) / "manager"
                bundle.mkdir(mode=0o700)
                for name in SCRIPTS:
                    write(bundle / name, read(self.op.inbox / name, "package", 1024**2))
                checksum = self.op.management_digest(bundle)
                target = self.root / ("management-" + checksum)
                if os.path.lexists(target):
                    require(not target.is_symlink() and self.op.management_digest(target) == checksum, "conflict")
                else:
                    bundle.rename(target)
            self.op.save(management=checksum, format=2, management_pending=True)
        if self.state.get("management_pending"):
            self.op.schedule()
            self.op.check_units(False)
            self.op.save(management_pending=False)

    def boot_service(self):
        return (
            "[Unit]\nDescription=Проверка и запуск HTTPS MyWork\n"
            "After=docker.service network-online.target\nPartOf=docker.service\nStartLimitIntervalSec=0\n"
            "[Service]\nType=oneshot\nRemainAfterExit=yes\nRestart=on-failure\nRestartSec=30s\n"
            "TimeoutStartSec=5min\nUMask=0077\n"
            f"ExecStart=/usr/bin/python3 -I -B {self.op.manager}/vps.py boot\n"
            "[Install]\nWantedBy=docker.service\n"
        ).encode()

    def unit(self, name, content, create=False):
        path = UNITS / name
        info = self.op.unit_status(name)
        if (path.is_symlink() or os.path.lexists(UNITS / (name + ".d")) or info.get("DropInPaths")
                or info.get("NeedDaemonReload") == "yes"):
            self.op.fail("ownership", "override", name)
        if not os.path.lexists(path):
            if not create or info.get("LoadState") != "not-found" or info.get("FragmentPath"):
                self.op.fail("ownership", "foreign", name)
            write(path, content, 0o644)
        elif (read(path, "conflict") != content or info.get("FragmentPath") != str(path)
              or info.get("LoadState") != "loaded"):
            self.op.fail("ownership", "modified", name)
        return info

    def check_boot(self):
        return self.unit(self.boot, self.boot_service())

    def enable_boot(self):
        self.unit(self.boot, self.boot_service(), True)
        run("systemctl", "daemon-reload", error="proxy")
        self.check_boot()
        run("systemctl", "enable", self.boot, error="proxy")
        require(self.check_boot().get("UnitFileState") == "enabled", "proxy")

    def timer_units(self, transition):
        name = "mywork-vps-rollback-" + transition["id"]
        deadline = datetime.fromtimestamp(transition["deadline"], ZoneInfo("UTC")).strftime("%Y-%m-%d %H:%M:%S")
        service = (
            "[Unit]\nDescription=Возврат прежнего HTTPS MyWork\nAfter=docker.service network-online.target\n"
            "StartLimitIntervalSec=0\n[Service]\nType=oneshot\nUMask=0077\nRestart=on-failure\nRestartSec=10s\n"
            f"ExecStart=/usr/bin/python3 -I -B {self.op.manager}/vps.py rollback\n"
        ).encode()
        timer = (
            "[Unit]\nDescription=Срок подтверждения HTTPS MyWork\n[Timer]\n"
            f"OnCalendar={deadline} UTC\nPersistent=true\nAccuracySec=1s\n"
            "[Install]\nWantedBy=timers.target\n"
        ).encode()
        return {name + ".service": service, name + ".timer": timer}

    def timer(self, transition, enable):
        units = self.timer_units(transition)
        for name, content in units.items():
            self.unit(name, content, enable)
        timer = next(k for k in units if k.endswith(".timer"))
        if enable:
            run("systemctl", "daemon-reload", error="proxy")
            for name, content in units.items():
                self.unit(name, content)
        run("systemctl", "enable" if enable else "disable", "--now", timer, error="proxy")
        if enable:
            status = self.unit(timer, units[timer])
            require(status.get("ActiveState") == "active" and status.get("UnitFileState") == "enabled",
                    "proxy")

    def project_id(self, spec):
        tls_path(self.root, spec["tls"])
        return "mywork-https-" + self.state["install_id"] + "-" + spec["tls"][4:]

    def inspect_proxy(self, spec, fresh=False):
        self.op.check_paths()
        project = self.project_id(spec)
        label = "label=com.docker.compose.project=" + project
        matches = run("docker", "ps", "-aq", "--no-trunc", "--filter", label, error="docker").decode().split()
        named = self.op.containers().get(project + "-proxy-1")
        for kind in ("network", "volume"):
            if run("docker", kind, "ls", "-q", "--filter", label, error="docker").strip():
                self.op.fail("ownership", "foreign", project)
        if fresh:
            if named or matches:
                self.op.fail("ownership", "foreign", project)
            return
        if (not named or matches != [named["ID"]] or not re.fullmatch("[0-9a-f]{64}", matches[0])
                or spec.get("id", matches[0]) != matches[0]):
            self.op.fail("ownership", "foreign", project)
        info = parse(run("docker", "container", "inspect", "--format", CONTAINER_DETAILS, matches[0],
                         error="proxy"), "conflict")
        host, config = info["HostConfig"], info["Config"]
        labels = config["Labels"]
        folder = tls_path(self.root, spec["tls"])
        mounts = {m["Destination"]: m for m in info["Mounts"] if m["Type"] == "bind"}
        images = (PROXY_IMAGE, PROXY_IMAGE.replace(":stable-alpine", ""))
        require(labels.get("io.mywork.installation") == self.state["install_id"]
                and labels.get("com.docker.compose.project") == project
                and labels.get("com.docker.compose.service") == "proxy"
                and labels.get("com.docker.compose.oneoff", "").lower() == "false"
                and labels.get("com.docker.compose.project.config_files") == str(self.op.manager / "proxy.compose.yaml")
                and config["Image"] in images and info["Image"] == spec["image"]
                and config["User"] == "101:101" and config["Entrypoint"] == ["/usr/sbin/nginx"]
                and config["Cmd"] == ["-g", "daemon off;", "-c", "/run/mywork/proxy.conf"]
                and host["NetworkMode"] == "host" and host["ReadonlyRootfs"] and not host.get("Privileged")
                and not host.get("CapAdd") and host["CapDrop"] == ["ALL"]
                and host["SecurityOpt"] in (["no-new-privileges:true"], ["no-new-privileges"])
                and host["RestartPolicy"]["Name"] == "no"
                and len(mounts) == 3 and all(m["Type"] in ("tmpfs", "bind") for m in info["Mounts"]), "conflict")
        for name in ("server.key", "proxy.conf", "chain.crt"):
            mount = mounts.get("/run/mywork/" + name)
            if (not mount or mount["Source"] != str(folder / name) or mount["RW"]
                    or hashlib.sha256(read(folder / name, "conflict")).hexdigest() != spec["hashes"][name]):
                self.op.fail("ownership", "modified", str(folder / name))
        spec["id"] = matches[0]
        return info["State"]["Running"]

    def create_proxy(self, folder, endpoint, image):
        template = read(self.op.manager / "proxy.conf", "package").decode()
        values = dict(IP=endpoint["ip"], BIND=endpoint["bind"], PORT=endpoint["https_port"],
                      API_PORT=self.state["api_port"], SOURCE=endpoint["source"])
        for key, value in values.items():
            template = template.replace("@" + key + "@", str(value))
        write(folder / "proxy.conf", template.encode(), 0o444)
        spec = dict(tls=folder.name, image=image, hashes={name: hashlib.sha256(read(folder / name)).hexdigest()
                    for name in ("server.key", "chain.crt", "proxy.conf")})
        self.inspect_proxy(spec, fresh=True)
        run("docker", "compose", "-p", self.project_id(spec), "-f", self.op.manager / "proxy.compose.yaml",
            "create", "--no-recreate", "--no-build", "--pull", "never", "proxy", error="proxy",
            env=dict(COMPOSE_DISABLE_ENV_FILE="1", MW_TLS=str(folder), MW_VPS_ID=self.state["install_id"]))
        require(not self.inspect_proxy(spec), "conflict")
        return spec

    def stop_running(self, spec):
        run("docker", "stop", "-t", "10", spec["id"], error="proxy", timeout=30)
        require(not self.inspect_proxy(spec), "proxy")

    def stop(self, spec, remove=False):
        if self.inspect_proxy(spec):
            self.stop_running(spec)
        if remove:
            require(not self.inspect_proxy(spec), "proxy")
            run("docker", "rm", spec["id"], error="proxy")

    def require_free(self, port):
        # Публикация через DNAT не всегда создаёт сокет на хосте.
        self.op.listeners.clear()
        self.op.containers()
        if port in self.op.listeners or not port_free(port, required=True):
            self.op.fail("port", "occupied", "https", "port", port, choose_port(TLS_PORTS, self.op.listeners))

    def start(self, spec, endpoint, *, resuming=False):
        if not self.inspect_proxy(spec):
            self.backend()
            self.require_free(endpoint["https_port"])
            with self.stage("proxy", "start", self.project_id(spec)):
                run("docker", "start", spec["id"], error="proxy", timeout=45)
        if resuming:
            require(self.inspect_proxy(spec), "proxy")
            self.end_pause()
        self.verify_retry(tls_path(self.root, spec["tls"]), endpoint)
        require(self.inspect_proxy(spec), "proxy")

    def verify_retry(self, folder, endpoint):
        bind = "127.0.0.1" if endpoint["bind"] == "0.0.0.0" else endpoint["bind"]
        with self.stage("https_local", "verify", bind):
            for attempt in range(10):
                try:
                    self.op.verify_https(endpoint["ip"], folder / "ca.crt", bind, endpoint["https_port"])
                    return
                except Failure:
                    if attempt == 9:
                        raise
                    time.sleep(0.5)

    def certificate(self, request, keep=False, legacy=False):
        ip, ca = request["ip"], request["ca_sha256"]
        require(re.fullmatch(r"[0-9a-f]{64}", ca) and (not self.state.get("ca") or self.state["ca"] == ca),
                "certificate")
        folder = self.root / ("tls-" + secrets.token_hex(12))
        folder.mkdir(mode=0o700)
        source = tls_path(self.root, self.state["tls"]) if keep else self.op.inbox
        with self.stage("certificate", "authority", "ca.crt", "certificate"):
            verify_ca(source, ca)
            cert = read(source / "ca.crt", "certificate").strip()
            chain = read(source / ("chain.crt" if keep else "server.crt"), "certificate").strip()
            if not keep:
                for data in (cert, chain):
                    require(re.fullmatch(rb"-----BEGIN CERTIFICATE-----[a-zA-Z0-9+/=\r\n]+-----END CERTIFICATE-----",
                                         data), "certificate")
                chain += b"\n" + cert
            write(folder / "ca.crt", cert + b"\n")
            write(folder / "chain.crt", chain + b"\n", 0o444)
            # Вне контейнера закрыты оба родительских каталога с режимом 0700.
            write(folder / "server.key", read(source / "server.key", "certificate"), 0o600 if legacy else 0o444)
        self.verify_pair(folder, ip)
        record(f"Сертификат · IP {ip} проверен · SHA-256 центра сертификации {ca}")
        return folder

    def verify_pair(self, folder, ip, *, ownership_only=False):
        with self.stage("certificate", "ip", ip, "certificate"):
            san = run("openssl", "x509", "-in", folder / "chain.crt", "-noout", "-ext", "subjectAltName",
                      error="certificate")
            require(san.strip() and san.splitlines()[-1].strip() == f"IP Address:{ip}".encode(), "certificate")
        # Истечение срока не меняет владельца службы. При выдаче и при
        # соединении TLS срок по-прежнему проверяется в полном объёме.
        if not ownership_only:
            with self.stage("certificate", "expired", ip, "certificate"):
                run("openssl", "x509", "-in", folder / "chain.crt", "-checkend", "0", "-noout", error="certificate")
        flags = ("-no_check_time",) if ownership_only else ()
        with self.stage("certificate", "signature", ip, "certificate"):
            run("openssl", "verify", *flags, "-purpose", "sslserver", "-verify_ip", ip, "-CAfile", folder / "ca.crt",
                "-no-CApath", "-no-CAstore", folder / "chain.crt", error="certificate")
            key = run("openssl", "pkey", "-in", folder / "server.key", "-pubout", error="certificate")
            require(key and key == run("openssl", "x509", "-in", folder / "chain.crt", "-pubkey", "-noout",
                                       error="certificate"), "certificate")

    def firewall(self, view):
        status = self.op.reply.get("inspection", {}).get("ufw", "active")
        if status != "active":
            return status, []
        try:
            for unit in ("firewalld.service", "nftables.service"):
                info = self.op.unit_status(unit)
                if info.get("LoadState") != "not-found" and info.get("ActiveState") != "inactive":
                    return "conflict", []
            text = run("ufw", "status", "verbose", error="firewall", timeout=10).decode()
            if not text.startswith("Status: active\n"):
                return "unknown", []
            return classify_rules(text, view, (self.state.get("ufw_rule") or {}).get("marker"))
        except (Failure, UnicodeError) as exc:
            return ("denied" if str(exc) == "permission" else "unknown"), []

    def rule_command(self, view, marker, delete=False):
        args = ("--force", "delete") if delete else ()
        run("ufw", *args, "allow", "in", "proto", "tcp", "from", view["source"],
            "to", view["bind"], "port", str(view["https_port"]), "comment", marker,
            error="firewall", timeout=20)

    def allow(self, view):
        with self.stage("ufw", "rule", "https", "firewall"):
            require(view["rule"] == "available" and not self.state.get("ufw_rule"), "firewall")
            status, rows = self.firewall(view)
            require(status == "available" and digest(rows) == self.reviewed_rules, "firewall")
            marker = "mywork-" + self.state["install_id"] + "-" + secrets.token_hex(8)
            # Сохраняем исходную опись до команды, ответ на которую может потеряться.
            self.op.save(ufw_rule=dict(marker=marker, before=digest(rows)))
        # Пока читаем UFW и сохраняем опись, таймер ждёт блокировку MyWork.
        self.require_time()
        with self.stage("ufw", "rule", "https", "firewall"):
            self.rule_command(view, marker)
            status, after = self.firewall(view)
            # IPv4 ставится перед IPv6. За вычетом нашей записи порядок прежний.
            require(status == "owned" and len(after) == len(rows) + 1
                    and [row for row in after if row[-1] != marker] == rows, "firewall")
            self.op.save(ufw_rule=dict(self.state["ufw_rule"], after=digest(after)))

    def remove_rule(self, view):
        receipt = self.state.get("ufw_rule")
        if not receipt:
            return
        marker = receipt["marker"]
        status, rows = self.firewall(view)
        if status == "changed" and digest(rows) == receipt["before"]:
            # Команда добавления не вступила в силу или удаление завершилось без ответа.
            self.op.save(ufw_rule=None)
            return
        if status != "owned":
            raise Failure("firewall", issue("ufw", "changed", "https"))
        self.rule_command(view, marker, True)
        status, after = self.firewall(view)
        require(status == "changed" and after == [row for row in rows if row[-1] != marker], "firewall")
        self.op.save(ufw_rule=None)

    def backup_ready(self):
        item = self.state.get("last_backup")
        if not item or self.state.get("last_verified_backup") != item["name"]:
            return False
        with contextlib.suppress(Failure, OSError):
            return 0 <= time.time() - item["time"] <= 86400 and self.op.last_copy().is_dir()
        return False

    def current(self, observe=False):
        self.op.listeners.clear()
        self.op.preflight()
        report = self.op.reply["inspection"]
        view = self.op.reply["https"] = https_summary(self.state)
        self.op.reply["error"] = None
        view["backup_ready"] = self.backup_ready()
        with self.stage("ownership", "listener", "http", "conflict"):
            backend = self.backend()
        failure = None
        if self.state["public"]:
            tls = tls_path(self.root, self.state.get("tls"))
            with self.stage("certificate", "authority", "ca.crt", "certificate"):
                verify_ca(tls, self.state.get("ca"))
            bind = "127.0.0.1"
            running = True
            view["local"] = "failed"
            with self.stage("ownership", "foreign", "https", "conflict"):
                if view["proxy"] == "legacy":
                    running, enabled = self.check_legacy(self.state, active=None)
                    require(not running or enabled, "conflict")
                    if not running:
                        # Остановку подтверждаем без запуска nginx и без
                        # подмены конфликта на занятом порту отказом TLS.
                        self.require_free(view["https_port"])
                        self.pause_digest(self.state)
                else:
                    require(view["proxy"] == "container", "conflict")
                    bind = view["bind"]
                    self.check_boot()
                    running = self.inspect_proxy(self.state["container"])
            # Владение проверено отдельно. Недоступность службы не мешает
            # отменить собственную попытку, но не разрешает открывать доступ.
            try:
                if not running:
                    resource = "nginx.service" if view["proxy"] == "legacy" else "https"
                    raise Failure("proxy", issue("proxy", "stopped", resource))
                with self.stage("https_local", "verify", bind):
                    self.op.verify_https(view["ip"], tls / "ca.crt", bind, view["https_port"])
                view["local"] = "ok"
            except Failure as exc:
                if not observe or not exc.cause or exc.cause["code"] in ("identity", "leaf"):
                    raise
                view["issue"] = exc.cause
                failure = exc.cause["code"]
            view["rule"], rows = self.firewall(view)
        else:
            view["rule"] = "unknown" if report["ufw"] == "active" else report["ufw"]
            rows = []
        self.reviewed_rules = digest(rows)
        reviewed = {key: report.get(key) for key in ("docker", "engine_version", "compose_version", "ufw",
                    "services_status", "addresses", "addresses_known", "http_port", "https_port")}
        view["revision"] = digest([self.state["install_id"], self.op.config["version"], backend, reviewed,
                                   {key: self.state.get(key) for key in ROUTE}, view["backup_ready"],
                                   view["rule"], self.reviewed_rules, self.state.get("deadline"), failure])
        return view

    def check_request(self, action, request, view):
        shared = {"install_id", "operation_id"}
        if action == "diagnose":
            require(set(request) == shared, "request")
            return
        specific = {"ca_sha256", "mode"} if action == "publish" else {"publication_id"}
        require(set(request) == shared | set(ENDPOINT) | {"revision"} | specific, "request")
        if request["revision"] != view["revision"]:
            self.op.fail("approval", "changed", "https", "identity")
        if view["local"] == "failed" and action != "cancel_https":
            if not (action == "publish" and request.get("mode") == "renew"
                    and view["issue"]["stage"] == "certificate" and view["issue"]["code"] == "expired"):
                raise Failure("proxy", view["issue"])
        endpoint = {k: request[k] for k in ENDPOINT}
        require(type(endpoint["https_port"]) is int and endpoint["https_port"] in TLS_PORTS, "request")
        if action != "publish":
            require(view["status"] == "pending" and view["proxy"] == "container"
                    and valid_id(request["publication_id"]) and request["publication_id"] == view["publication_id"]
                    and all(endpoint[k] == view[k] for k in ENDPOINT), "identity")
            return
        mode = request["mode"]
        require(mode in ("new", "renew", "migrate") and isinstance(request["ca_sha256"], str)
                and re.fullmatch(r"[a-f0-9]{64}", request["ca_sha256"]), "request")
        require(not self.state.get("transition"), "busy")
        if mode == "new":
            require(view["proxy"] == "none" and not self.state["public"], "identity")
        else:
            require(view["status"] == "confirmed" and view["ip"] == request["ip"]
                    and view["https_port"] == request["https_port"], "identity")
            if view["ca_sha256"] != request["ca_sha256"]:
                self.op.fail("certificate", "authority", "ca.crt", "certificate")
            if mode == "renew":
                require(all(endpoint[k] == view[k] for k in ENDPOINT), "identity")
                if view["proxy"] == "legacy":
                    return
            else:
                require(view["proxy"] == "legacy", "identity")
                if not view["backup_ready"]:
                    self.op.fail("backup", "required", "https", "backup")
        report = self.op.reply["inspection"]
        require(report["services_status"] == "checked" and report["addresses_known"]
                and any(item["address"] == ipv4(endpoint["bind"]) for item in report["addresses"]), "request")
        try:
            network = ipaddress.IPv4Network(endpoint["source"], strict=True)
        except (ValueError, TypeError):
            raise Failure("request") from None
        require(str(network) == endpoint["source"] and not (network.is_multicast or network.is_loopback
                or network.is_reserved or network.is_link_local), "request")

    def legacy_renew(self, folder, operation_id):
        before = tls_path(self.root, self.state["tls"])
        previous = read(before / "proxy.conf", "conflict")
        updated = previous.replace(str(before).encode(), str(folder).encode())
        write(folder / "proxy.conf", updated)
        run("nginx", "-t", "-q", "-c", folder / "proxy.conf", error="certificate")
        self.check_legacy(self.state)
        target = self.root / "proxy.conf"
        write(target, updated)
        try:
            with self.stage("proxy", "reload", "nginx.service"):
                run("systemctl", "reload", "nginx.service", error="proxy")
            self.verify_retry(folder, https_summary(self.state))
            self.check_legacy(dict(self.state, tls=folder.name))
            self.op.save(tls=folder.name, publication_id=operation_id, https_paused=False,
                         https_pause_digest=None, rollback="none", rollback_issue=None)
        except (OSError, Failure) as exc:
            primary = getattr(exc, "cause", None) or issue("proxy", "failed", "nginx.service")
            self.op.reply.setdefault("issue", primary)
            record("Начат откат сертификата nginx")
            try:
                self.check_legacy(dict(self.state, tls=folder.name))
                write(target, previous)
                with self.stage("rollback", "reload", "nginx.service"):
                    run("systemctl", "reload", "nginx.service", error="proxy")
                self.verify_retry(before, https_summary(self.state))
            except (OSError, Failure) as secondary:
                reason = getattr(secondary, "cause", None) or issue("rollback", "failed", "nginx.service")
                self.op.save(https_issue=primary, rollback="failed", rollback_issue=reason)
                record("Не удалось вернуть предыдущий сертификат nginx", True)
            else:
                self.op.save(https_issue=primary, rollback="ok", rollback_issue=None)
                record("Откат сертификата nginx завершён")
            raise

    def trial(self, folder, request, image):
        port = choose_port(TLS_PORTS, set(self.op.listeners) | {request["https_port"]})
        if not port:
            self.op.fail("port", "unavailable", "https_trial", "port")
        probe = dict(request, bind="127.0.0.1", source="127.0.0.1/32", https_port=port)
        with tempfile.TemporaryDirectory(dir=self.root) as tmp:
            # Временный контейнер читает только копии открытой цепочки и ключа сервера.
            stage = self.root / ("tls-" + secrets.token_hex(12))
            stage.mkdir(mode=0o700)
            try:
                for name in ("server.key", "chain.crt", "ca.crt"):
                    write(stage / name, read(folder / name), 0o444)
                candidate = self.create_proxy(stage, probe, image)
                try:
                    self.start(candidate, probe)
                finally:
                    self.stop(candidate, True)
            finally:
                stage.rename(Path(tmp) / "trial")

    def publish(self, request, view):
        mode = request["mode"]
        legacy = view["proxy"] == "legacy"
        folder = self.certificate(request, keep=mode == "migrate", legacy=legacy and mode == "renew")
        if legacy and mode == "renew":
            self.legacy_renew(folder, request["operation_id"])
            return
        self.ensure_manager()
        with self.stage("proxy_image", "pull", PROXY_IMAGE):
            run("docker", "pull", "--platform=linux/amd64", PROXY_IMAGE, error="proxy", timeout=1200)
        with self.stage("proxy_image", "platform", PROXY_IMAGE):
            value = run("docker", "image", "inspect", "--format", "{{.Os}}/{{.Architecture}} {{.Id}}",
                        PROXY_IMAGE, error="proxy").strip().decode()
            require(re.fullmatch(r"linux/amd64 sha256:[0-9a-f]{64}", value), "proxy")
            image = value.split()[1]
        if mode == "migrate":
            with self.stage("proxy", "trial", "127.0.0.1"):
                self.trial(folder, request, image)
        with self.stage("proxy", "create", "https"):
            candidate = self.create_proxy(folder, request, image)
            self.enable_boot()
        previous = {key: self.state.get(key) for key in ROUTE}
        previous.update(proxy=view["proxy"], https_status=view["status"])
        transition = dict(id=request["operation_id"], candidate=candidate, previous=previous, mode=mode)
        if mode == "migrate":
            transition["deadline"] = int(time.time()) + 300
            with self.stage("rollback", "timer", "https"):
                self.timer(transition, True)
        self.op.save(transition=transition, deadline=transition.get("deadline"), https_status="switching",
                     rollback="none", rollback_issue=None, https_issue=None)
        try:
            if mode == "migrate":
                self.check_legacy(self.state)
                require(self.backup_ready(), "backup")
                require(time.time() < transition["deadline"], "identity")
                run("systemctl", "disable", "--now", "nginx.service", error="proxy")
                self.check_legacy(self.state, False)
            elif mode == "renew":
                self.stop(previous["container"])
            self.start(candidate, request)
            renewing = mode == "renew"
            self.op.save(public=True, tls=folder.name, tls_port=request["https_port"], ca=request["ca_sha256"],
                         proxy="container", ip=request["ip"], bind=request["bind"], source=request["source"],
                         step="ready", https_paused=False, https_pause_digest=None, container=candidate,
                         publication_id=request["operation_id"],
                         https_status="confirmed" if renewing else "pending",
                         transition=transition if mode == "migrate" else None)
        except (Failure, OSError) as exc:
            self.rollback(transition, exc)
            raise
        if mode == "renew":
            self.stop(previous["container"], True)
        self.op.cleanup()

    def rollback(self, transition, cause=None):
        record("Начат откат публикации HTTPS")
        prior = transition["previous"]
        primary = getattr(cause, "cause", None)
        if cause and not primary:
            primary = issue("proxy", str(cause) if isinstance(cause, Failure) else "internal", "https")
        firewall_issue = None
        if primary:
            self.op.reply.setdefault("issue", primary)
        try:
            self.op.save(https_status="switching", https_issue=primary)
            self.stop(transition["candidate"])
            if self.state.get("ufw_rule") and not prior.get("ufw_rule"):
                try:
                    self.remove_rule(https_summary(self.state))
                except (Failure, OSError) as exc:
                    # Изменённое правило оставляем администратору. Возврат
                    # прежней службы от него не зависит.
                    firewall_issue = getattr(exc, "cause", None) or issue("ufw", "failed", "https")
                    record("Не удалось отменить изменение UFW", True)
            if prior["proxy"] == "legacy":
                self.backend()
                self.restore_legacy(prior)
            elif prior["proxy"] == "container":
                self.start(prior["container"], https_summary(prior))
            if prior["proxy"] != "container":
                self.check_boot()
                # При восстановлении в ExecStart не останавливаем самих себя.
                run("systemctl", "disable", self.boot, error="proxy")
            self.op.save(**prior, transition=None, deadline=None,
                         rollback="failed" if firewall_issue else "ok", rollback_issue=firewall_issue)
            record("Откат публикации HTTPS завершён" if not firewall_issue
                   else "Маршрут восстановлен, проверьте правило UFW")
        except (Failure, OSError) as exc:
            record("Ошибка отката публикации HTTPS", True)
            reason = getattr(exc, "cause", None) or issue("rollback", "failed", "https")
            self.op.save(https_status="failed", rollback="failed", rollback_issue=reason)
            if cause:
                raise cause
            raise Failure("proxy", reason) from None
        self.stop(transition["candidate"], True)
        if transition.get("deadline"):
            self.timer(transition, False)
        if firewall_issue:
            raise Failure("firewall", firewall_issue)

    def cancel(self):
        transition = self.state.get("transition")
        if not transition:
            transition = dict(candidate=self.state["container"], mode="new",
                              previous=dict(public=False, proxy="none", tls_port=self.state["tls_port"],
                                            bind=None, source=None, ip=None, tls=None, container=None,
                                            publication_id=None, ufw_rule=None, https_status="off", step="private_ready"))
            self.op.save(transition=transition)
        self.rollback(transition)

    def pause_digest(self, route):
        folder = tls_path(self.root, route["tls"])
        with self.stage("certificate", "authority", "ca.crt", "certificate"):
            verify_ca(folder, route.get("ca"))
        # У контейнера с момента создания есть опись файлов. У прежней
        # службы её не было. Связываем новую паузу с проверенной парой.
        files = {name: hashlib.sha256(read(folder / name, "certificate")).hexdigest()
                 for name in ("server.key", "chain.crt")}
        container = route.get("container")
        if container:
            require(container["tls"] == route["tls"]
                    and all(container["hashes"][key] == value for key, value in files.items()), "conflict")
        self.verify_pair(folder, route["ip"], ownership_only=True)
        value = digest([self.state["install_id"], self.state["api_port"], route["tls"], route["ca"],
                        route["ip"], route["tls_port"], route.get("bind"), route.get("source"), container or files])
        if route.get("https_paused") and route.get("https_pause_digest") not in (None, value):
            self.op.fail("ownership", "modified", "https")
        return value

    def needs_stop(self, paused):
        if self.state.get("proxy") == "container":
            unit = self.check_boot()
            running = self.inspect_proxy(self.state["container"])
            if running or paused:
                require(unit.get("UnitFileState") == "enabled", "conflict")
            return running
        running, enabled = self.check_legacy(self.state, active=None)
        if not paused and not running:
            self.op.fail("proxy", "stopped", "nginx.service", "proxy")
        require(paused or enabled, "conflict")
        return running or enabled

    def pause(self):
        if not self.state["public"]:
            return
        paused = self.state.get("https_paused") is True
        stop = self.needs_stop(paused)
        # Уже выключенный администратором контейнер оставляем выключенным.
        if paused:
            self.pause_digest(self.state)
        elif stop:
            # После fsync можно безопасно пережить обрыв до ответа Docker
            # или между отключением автозапуска и остановкой службы.
            self.op.save(https_paused=True, https_pause_digest=self.pause_digest(self.state))
            try:
                # Блокировка MyWork не распространяется на администратора.
                self.pause_digest(self.state)
                require(self.needs_stop(False), "conflict")
            except (Failure, OSError):
                self.op.save(https_paused=False, https_pause_digest=None)
                raise
        if stop:
            if self.state.get("proxy") == "container":
                self.stop_running(self.state["container"])
            else:
                run("systemctl", "disable", "--now", "nginx.service", error="proxy")
                self.check_legacy(self.state, False)
        self.require_free(self.state["tls_port"])

    def end_pause(self):
        # Служба уже запущена. Даже при отказе TLS следующая остановка
        # может принадлежать администратору, прежнее разрешение исчерпано.
        self.op.save(https_paused=False, https_pause_digest=None)

    def resume(self, *, boot=False):
        paused = self.state.get("https_paused") is True
        if not self.state["public"] or self.state["state"] != "active" or not (paused or boot):
            return
        self.backend()
        if self.state.get("proxy") == "container":
            require(self.check_boot().get("UnitFileState") == "enabled", "conflict")
            self.pause_digest(self.state)
            self.start(self.state["container"], https_summary(self.state), resuming=paused)
        elif paused:
            self.restore_legacy(self.state, resuming=True)

    def archive(self):
        if self.state.get("proxy") == "container":
            require(not self.inspect_proxy(self.state["container"]), "conflict")
            if self.state.get("ufw_rule"):
                try:
                    self.remove_rule(https_summary(self.state))
                except (Failure, OSError) as exc:
                    # И приложение, и БД уже остановлены, возврат подтверждён.
                    # Отдельное предупреждение не блокирует завершение архивации.
                    record("После возврата мастерской проверьте правило UFW", True)
                    return getattr(exc, "cause", None) or issue("ufw", "failed", "https")
        return None

    def expired(self):
        return self.state.get("deadline") and time.time() >= self.state["deadline"]

    def require_time(self):
        if self.expired():
            self.system_action("rollback")
            self.op.fail("approval", "expired", "https", "identity")

    def system_action(self, action):
        transition = self.state.get("transition")
        if self.expired() and transition:
            self.rollback(transition, Failure("identity", issue("approval", "expired", "https")))
        elif action == "boot" and self.state["state"] == "active":
            if transition and not transition.get("deadline"):
                self.rollback(transition, Failure("uncertain", issue("proxy", "interrupted", "https")))
            elif self.state.get("proxy") == "container":
                self.resume(boot=True)

    def execute(self, action, request):
        require(valid_id(request.get("operation_id")), "request")
        receipt = self.state.get("https_receipt")
        fingerprint = digest([action, request])
        try:
            if action != "diagnose":
                self.require_time()
            if receipt and receipt["id"] == request["operation_id"] and action != "diagnose":
                require(receipt["digest"] == fingerprint, "identity")
                self.current()
                return
            if action == "publish":
                ipv4(request.get("ip"))
                port = request.get("https_port", self.state["tls_port"])
                require(type(port) is int and port in TLS_PORTS, "request")
                if not self.state["public"] and not port_free(port, required=True):
                    self.op.fail("port", "occupied", "https", "port", port, choose_port(TLS_PORTS))
            view = self.current(observe=True)
            self.check_request(action, request, view)
            if action == "diagnose":
                return
            self.require_time()
            if action == "publish":
                self.publish(request, view)
            elif action == "allow_https":
                self.allow(view)
            elif action == "cancel_https":
                self.cancel()
            elif action == "confirm_https":
                transition = self.state.get("transition")
                self.op.save(https_status="confirmed", transition=None, deadline=None)
                if transition:
                    self.timer(transition, False)
            self.op.save(https_receipt=dict(id=request["operation_id"], digest=fingerprint),
                         error=None, https_issue=None)
            self.current()
        except (Failure, OSError) as exc:
            code = str(exc) if isinstance(exc, Failure) else "internal"
            primary = self.op.reply.setdefault("issue", getattr(exc, "cause", None) or issue(action, code, "https"))
            if (action != "diagnose" and code not in ("request", "identity")
                    and self.state.get("rollback") != "failed"):
                self.op.save(https_issue=primary)
            if action != "diagnose":
                self.op.reply["https"] = https_summary(self.state)
            raise
