# Hướng dẫn tích hợp Ashen Wilds Server Launcher

Tài liệu này mô tả kiến trúc bộ Launcher Server bằng Rust đặt tại `D:\dev\AshenWild server` và các đầu cắm cần có phía `AshenWildsServer` (C++) để cả bản Windows Launcher lẫn bản Web Panel trên VPS Linux đều điều khiển được trọn vẹn.

## 1. Cấu trúc thư mục

- `D:\dev\AshenWild server\Cargo.toml`: Rust workspace gom toàn bộ 3 crate.
- `D:\dev\AshenWild server\crates\core-agent\`: Lõi điều khiển đa nền tảng (Windows và Linux), quản lý tiến trình `AshenWildsServer`, đọc `stdout`/`stderr`, gửi lệnh qua `stdin`, đo CPU/RAM bằng `sysinfo`, phân tích telemetry JSON, tải tài nguyên từ nhánh GitHub và chạy HTTP + WebSocket API (`axum`).
- `D:\dev\AshenWild server\win-launcher\`: Bản chạy desktop cho Windows (`ashenwilds-server-launcher.exe`), mở cửa sổ WebView2 gốc (`tao` + `wry`) trỏ tới `core-agent` cục bộ. Hỗ trợ thêm cờ `--web` để mở bằng trình duyệt.
- `D:\dev\AshenWild server\web-panel\`: Bản chạy không giao diện cho máy chủ Linux/VPS (`ashenwilds-web-panel`), không phụ thuộc thư viện đồ họa, bảo vệ bằng `--token` hoặc biến môi trường `ASHEN_PANEL_TOKEN`.
- `D:\dev\AshenWild server\ui\`: Giao diện quản lý nhúng thẳng vào binary Rust (`index.html`, `app.css`, `app.js`), xây dựng bằng token và thành phần từ Lucian UX/UI Prompt (`lucianlabs.dev/uxui-prompt`).
- `D:\dev\AshenWild server\.agents\skills\lucian-uxui\`: Skill Lucian UX/UI cài sẵn để các AI khác tra cứu và mở rộng giao diện về sau.

## 2. Yêu cầu cần bổ sung phía C++ (`AshenWildsServer`)

Launcher hiện đã chạy được với bản `AshenWildsServer` Giai đoạn 1 (khởi động, xem log, theo dõi CPU/RAM tiến trình, dừng tiến trình). Để kích hoạt đầy đủ tính năng nhập chat, gửi lệnh quản trị, danh sách người chơi và biểu đồ TPS/MSPT trong Launcher và Web Panel, phần C++ trong kho chính cần bổ sung ba mục sau:

### 2.1 Tham số dòng lệnh

Launcher khởi chạy server với các cờ:

```text
AshenWildsServer --bind <ip> --port <udp_port> --world <path> [--json-telemetry] [extra_args...]
```

Cần giữ tương thích các cờ `--bind`, `--port`, `--world` hiện tại và thêm cờ tùy chọn `--json-telemetry` (khi bật sẽ in dòng telemetry định kỳ 1 giây một lần ra `stdout`).

### 2.2 Giao thức lệnh qua `stdin`

Đọc từng dòng lệnh từ `stdin` trên luồng riêng (không chặn vòng lặp tick 20 Hz) và đẩy vào hàng đợi xử lý trong `Host::Tick()`. Các lệnh Launcher gửi xuống gồm:

| Lệnh | Ý nghĩa |
| --- | --- |
| `stop` | Lưu thế giới rồi thoát tiến trình sạch sẽ (Launcher chờ tối đa 3 giây trước khi buộc dừng). |
| `save` | Lưu thế giới và dữ liệu người chơi ngay lập tức. |
| `say <nội dung>` | Phát tin nhắn hệ thống `[Server] <nội dung>` tới mọi người chơi đang kết nối. |
| `list` | In danh sách người chơi đang trực tuyến ra `stdout`. |
| `kick <tên> [lý do]` | Ngắt kết nối người chơi theo tên. |
| `ban <tên> [lý do]` | Đưa người chơi vào danh sách cấm và ngắt kết nối. |
| `op <tên>` | Cấp quyền quản trị cho người chơi. |
| `status` | In tóm tắt trạng thái (TPS, số người chơi, số chunk). |
| `help` | Liệt kê các lệnh hỗ trợ. |

### 2.3 Định dạng telemetry có cấu trúc ra `stdout`

Mỗi 1 giây, in một dòng bắt đầu bằng `@telemetry ` kèm JSON một dòng. Launcher tự tách dòng này để cập nhật biểu đồ TPS, MSPT, số chunk, lưu lượng mạng và bảng người chơi (không làm rác khung console):

```json
@telemetry {"tps":20.0,"mspt":3.8,"chunks":64,"entities":18,"rx_kbps":14.2,"tx_kbps":31.6,"player_count":2,"players":[{"id":1,"name":"Alex","ping_ms":22,"x":10.5,"y":64.0,"z":-3.2}]}
```

Tất cả các trường đều là tùy chọn; nếu giai đoạn hiện tại chưa có trường nào (ví dụ `entities` hoặc `rx_kbps`) có thể bỏ qua.

## 3. Phân phối tài nguyên và bản build qua nhánh GitHub

Mỗi lần cập nhật game trên `main`, dùng `python tools/publish_server_dist.py --push` trong `D:\dev\RevantG` để build, kiểm tra và đẩy cả hai nhánh cùng lúc. Mã launcher được quản lý phiên bản tại `tools/server-launcher/`. Khi làm việc ở `D:\dev\AshenWild server`, đối chiếu mã Rust, UI và các tệp Cargo với bản trong kho trước khi phát hành. Đối chiếu `version` của `server-manifest.json` trên `server-dist` với SHA của `main`.

Launcher Windows và Web Panel Linux dùng [kho tải công khai](https://github.com/foxstudio-201/AshenWilds-Server) trên nhánh `main`. Kho này có lịch sử riêng. Chỉ đưa bộ chạy, dữ liệu máy chủ, giấy phép, hướng dẫn cài và `install.sh` vào đó. Không gửi khóa GitHub đến kho công khai. `python tools/publish_server_dist.py --push` đẩy hai nhánh của kho game trước, sau đó đẩy cùng cây tệp sang kho công khai. Nếu lần đẩy thứ hai lỗi, chạy lại và đối chiếu cả ba nhánh trước khi tạo Release.

Dùng `auto_update_app` cho ứng dụng quản trị và `auto_sync` cho tệp máy chủ. Mặc định cả hai đều bật. Ứng dụng đọc danh sách `launchers` tại commit đã ghim, kiểm tra SHA-256 và chạy thử `--version` trước khi thay. Giữ bản trước cùng thư mục với đuôi `.ashen-app-previous`. Khi cần quay lại, dừng dịch vụ và tắt `auto_update_app` trước khi khôi phục. Thử nâng cấp cả hai nền tảng bằng bản trong thư mục riêng. Kiểm tra máy chủ trống và lúc có người chơi.

Máy chủ chính dùng `playashenwild.lunarspace.site`. Bản Windows dùng WebSocket qua TLS trên cổng 443 khi nhập tên này hoặc tên kèm cổng mặc định. Tên miền khác dùng `wss://play.example.org`. Kiểm tra đồng thời hai phiên, thử vào lại và thử phòng cục bộ qua UDP. Chỉ chuyển đường dẫn `/game/v1` tới cổng 8788 trên loopback. Bảng quản trị dùng `https://panels.lunarspace.site`, chuyển tới cổng 8787 trên loopback. Kiểm tra API trả 401 khi thiếu khóa, thử đăng nhập, xem số liệu trực tiếp và đăng xuất. Khóa quản trị lấy từ `/etc/ashenwilds/auth` bằng quyền root. Không đưa khóa vào URL hay ảnh.

Cài mới trên Ubuntu 24.04 x64 theo [hướng dẫn cài máy chủ](https://github.com/foxstudio-201/AshenWilds-Server#linux-x64). Cấu hình dịch vụ ở `/etc/systemd/system/ashenwilds.service`, thư mục dữ liệu ở `/var/lib/ashenwilds/panel-data`. Giữ bản sao thế giới trước khi đổi cấu hình dịch vụ hoặc thử khôi phục.

Khi bấm Start hoặc Restart, ứng dụng kiểm tra SHA-256 của từng tệp trong nhóm hệ điều hành và nhóm chung. Mọi yêu cầu đọc tệp đều dùng cùng một commit. Chỉ tải tệp thiếu hoặc sai vào thư mục tạm, kiểm tra độ dài và SHA-256 trước khi thay. Nếu không liên lạc được GitHub, chỉ dùng bản đã xác minh còn nguyên vẹn. Khi dùng đường dẫn chương trình riêng, ứng dụng bỏ qua kiểm tra tự động. Để cập nhật thủ công, dừng máy chủ và chọn **GitHub Sync → Verify and update**.

Thử cài từ thư mục trống, làm hỏng một tệp mà giữ nguyên kích thước rồi xóa một tệp khác. Kiểm tra số tệp tải lại đúng bằng hai, lần tiếp theo bằng không. Giữ các thế giới và thiết lập của người chơi. Đọc quy trình chi tiết trong `docs/quy-uoc-ky-thuat.md` tại kho game.

## 4. Cách biên dịch và chạy

### Trên Windows (Desktop Launcher)

```powershell
cd "D:\dev\AshenWild server"
cargo build --release -p win-launcher
.\target\release\ashenwilds-server-launcher.exe
```

Hoặc chạy chế độ mở qua trình duyệt trên Windows:

```powershell
.\target\release\ashenwilds-server-launcher.exe --web --bind 127.0.0.1 --port 8787
```

### Trên Linux / VPS (Web Panel)

```bash
cargo build --release -p web-panel
./target/release/ashenwilds-web-panel --bind 0.0.0.0 --port 8787 --token "MAT_KHAU_QUAN_TRI"
```

Mở trình duyệt tới `http://<IP_VPS>:8787/?token=MAT_KHAU_QUAN_TRI` để dùng đúng giao diện console, chat, hiệu năng và đồng bộ GitHub như bản Windows.
