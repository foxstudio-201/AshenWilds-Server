set -euo pipefail
game=${1:?Provide the game domain}
panel=${2:?Provide the panel domain}
[[ $EUID == 0 && $(uname -m) == x86_64 && -d /run/systemd/system ]] || { echo 'Use root on Ubuntu 24.04 x64 with systemd.'; exit 1; }
for domain in "$game" "$panel"; do
    [[ $domain =~ ^([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}$ ]] || exit 1
done
[[ $game != "$panel" ]] || exit 1
export DEBIAN_FRONTEND=noninteractive
if ! command -v nginx >/dev/null || ! command -v certbot >/dev/null || ! command -v python3 >/dev/null; then
    apt-get update -qq
    apt-get install -y --no-install-recommends nginx certbot python3 ca-certificates
fi
state=/var/lib/ashenwilds
app=$state/bin/ashenwilds-web-panel
site=/etc/nginx/sites-available/ashenwild
tmp=$(mktemp -d)
trap 'rm -f "$tmp/panel" "$tmp/site"; rmdir "$tmp"' EXIT
if [[ ! -x "$app" ]]; then
    python3 - "$tmp/panel" <<'PY'
import sys, hashlib, json, urllib.request, re
repo="foxstudio-201/AshenWilds-Server"
def fetch(url,limit):
    with urllib.request.urlopen(url,timeout=90) as r:
        data=r.read(limit+1)
        if len(data)>limit: raise ValueError("Oversized file")
        return data
rev=json.loads(fetch("https://api.github.com/repos/"+repo+"/commits/main",2000000))["sha"]
if not re.fullmatch("[a-f0-9]{40}",rev): raise ValueError("Invalid commit")
base="https://raw.githubusercontent.com/"+repo+"/"+rev+"/"
manifest=json.loads(fetch(base+"server-manifest.json",1048576))
name="linux/ashenwilds-web-panel"
app,=[f for f in manifest["launchers"] if f["source"]==name and f["path"]==name]
data=fetch(base+name,104857600)
if manifest["schema"]!=1 or len(data)!=app["size"] or hashlib.sha256(data).hexdigest()!=app["sha256"] or not data.startswith(b"\x7fELF"): raise ValueError("Invalid panel download")
open(sys.argv[1],"wb").write(data)
PY
fi
if ! id -u ashenwilds >/dev/null 2>&1; then
    useradd --system --home-dir "$state" --shell /usr/sbin/nologin ashenwilds
fi
install -d -m 0750 -o ashenwilds -g ashenwilds "$state" "$state/bin" "$state/panel-data"
if [[ ! -x "$app" ]]; then
    install -m 0750 -o ashenwilds -g ashenwilds "$tmp/panel" "$app"
fi
runuser -u ashenwilds -- "$app" --version
install -d -m 0700 /etc/ashenwilds
if [[ ! -s /etc/ashenwilds/auth ]]; then
    (umask 077; python3 -c 'import secrets; print("ASHEN_PANEL_TOKEN="+secrets.token_urlsafe(40))' > /etc/ashenwilds/auth)
fi
if [[ ! -e "$state/panel-data/launcher.json" ]]; then
    runuser -u ashenwilds -- bash -c 'umask 077; cat > "$1"' bash "$state/panel-data/launcher.json" <<'END'
{"server_name":"Ashen Wilds","game_mode":"survival","bind_address":"127.0.0.1","port":27186,"view_distance":12,"max_players":8,"auto_restart":true,"auto_sync":true,"auto_update_app":true,"json_telemetry_flag":true}
END
fi
install -d /var/www/ashen/.well-known/acme-challenge
if [[ ! -f /etc/letsencrypt/live/ashenwild/fullchain.pem ]]; then
    cat >"$site" <<END
server {
    listen 80;
    server_name $game $panel;
    location ^~ /.well-known/acme-challenge/ { root /var/www/ashen; }
    location / { return 404; }
}
END
    ln -sfn "$site" /etc/nginx/sites-enabled/ashenwild
    nginx -t
    systemctl enable --now nginx
    systemctl reload nginx
fi
certbot certonly --webroot -w /var/www/ashen --cert-name ashenwild --non-interactive --agree-tos --register-unsafely-without-email --keep-until-expiring -d "$game" -d "$panel" --deploy-hook 'systemctl reload nginx'
cat >"$tmp/site" <<'END'
limit_req_zone $binary_remote_addr zone=awlogin:1m rate=12r/s;
server {
    listen 80;
    server_name GAME_HOST PANEL_HOST;
    location ^~ /.well-known/acme-challenge/ { root /var/www/ashen; }
    location / { return 301 https://$host$request_uri; }
}
server {
    listen 443 ssl;
    server_name GAME_HOST PANEL_HOST;
    ssl_certificate /etc/letsencrypt/live/ashenwild/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/ashenwild/privkey.pem;
    ssl_protocols TLSv1.2 TLSv1.3;
    server_tokens off;
    access_log off;
    if ($host !~ ^(HOST_REGEX)$) { return 444; }
    add_header Cache-Control "private, no-store" always;
    add_header Referrer-Policy no-referrer always;
    add_header X-Content-Type-Options nosniff always;
    add_header X-Frame-Options DENY always;
    add_header Content-Security-Policy "default-src 'self'; connect-src 'self' wss://PANEL_HOST; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'" always;
    client_max_body_size 32k;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_buffering off;
    proxy_read_timeout 240s;
    limit_req zone=awlogin burst=50 nodelay;
    location = /game/v1 {
        if ($host != GAME_HOST) { return 404; }
        proxy_pass http://127.0.0.1:8788;
    }
    location = /api/files/upload {
        if ($host != PANEL_HOST) { return 404; }
        client_max_body_size 64m;
        proxy_request_buffering off;
        proxy_pass http://127.0.0.1:8787;
    }
    location / {
        if ($host != PANEL_HOST) { return 404; }
        proxy_pass http://127.0.0.1:8787;
    }
}
END
pattern=$(printf '%s|%s' "$game" "$panel" | sed 's/\./[.]/g')
sed -e "s/GAME_HOST/$game/g;s/PANEL_HOST/$panel/g;s/HOST_REGEX/$pattern/g" "$tmp/site" > "$site"
ln -sfn "$site" /etc/nginx/sites-enabled/ashenwild
nginx -t
install -d /etc/systemd/system/certbot.service.d
printf '[Service]\nExecStartPost=/usr/sbin/nginx -s reload\n' >/etc/systemd/system/certbot.service.d/ashenwilds.conf
systemctl daemon-reload
systemctl enable --now nginx certbot.timer
systemctl reload nginx
cat >/etc/systemd/system/ashenwilds.service <<END
[Unit]
Description=Ashen Wilds dedicated server and panel
Wants=network-online.target
After=network-online.target

[Service]
User=ashenwilds
Group=ashenwilds
WorkingDirectory=$state
EnvironmentFile=/etc/ashenwilds/auth
Environment=ASHEN_GAME_DOMAIN=$game
Environment=ASHEN_MANAGED_VPS=1
ExecStart=$app --data-dir $state/panel-data --bind 127.0.0.1 --port 8787 --game-ws 8788 --autostart
Restart=on-failure
RestartSec=10
KillMode=mixed
TimeoutStopSec=40
UMask=0077
NoNewPrivileges=true
ProtectSystem=strict
ReadWritePaths=$state
PrivateTmp=true
PrivateDevices=true
ProtectHome=true
ProtectKernelTunables=true
ProtectControlGroups=true
RestrictSUIDSGID=true
CapabilityBoundingSet=

[Install]
WantedBy=multi-user.target
END
systemctl daemon-reload
systemctl enable --now ashenwilds
printf 'Server  %s\nPanel   https://%s\nView your panel token with sudo cat /etc/ashenwilds/auth\n' "$game" "$panel"
