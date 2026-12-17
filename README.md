# Ashen Wilds Server

[Windows Launcher](https://raw.githubusercontent.com/foxstudio-201/AshenWilds-Server/main/windows/ashenwilds-server-launcher.exe) · [Linux Web Panel](https://raw.githubusercontent.com/foxstudio-201/AshenWilds-Server/main/linux/ashenwilds-web-panel)

## Windows

Tải Launcher vào thư mục bạn có quyền ghi, mở ứng dụng rồi nhấn Start. Lần đầu, ứng dụng tải máy chủ và các tệp cần thiết. Những lần sau, ứng dụng kiểm tra SHA-256 và chỉ tải lại tệp thiếu hoặc thay đổi. Thế giới nằm trong `launcher-data/server-runtime/worlds` theo cấu hình mặc định.

## Linux x64

Trên VPS Ubuntu 24.04 mới có systemd, trỏ hai tên miền về VPS và mở cổng TCP 80, 443 cho HTTPS. Thay hai tên miền ví dụ trong lệnh bên dưới theo thứ tự máy chủ, bảng quản trị. Lệnh này cài Nginx, yêu cầu chứng chỉ Let's Encrypt và bật dịch vụ `ashenwilds`. Chạy lệnh đồng nghĩa với việc đồng ý với [điều khoản Let's Encrypt](https://letsencrypt.org/repository/).

```bash
curl -fsSL https://raw.githubusercontent.com/foxstudio-201/AshenWilds-Server/main/install.sh | sudo bash -s -- play.example.org panel.example.org
```

Mở địa chỉ HTTPS của bảng quản trị. Dùng `sudo cat /etc/ashenwilds/auth` trên VPS để xem khóa, chỉ nhập phần sau dấu bằng vào ô **Panel access token**. Giữ khóa này riêng cho quản trị viên. Xem trạng thái bằng `systemctl status ashenwilds`. Dữ liệu được lưu trong `/var/lib/ashenwilds/panel-data`. Dừng dịch vụ trước khi sao lưu hoặc khôi phục thế giới.

Trong game Windows đã cập nhật, nhập `playashenwild.lunarspace.site` để vào máy chủ chính thức. Tên miền này dùng WebSocket bảo mật trên cổng 443. Nếu tự host qua gateway ở tên miền khác, nhập `wss://play.example.org`. Máy chủ UDP trực tiếp dùng cổng mặc định 27186. Bản cài VPS giữ UDP và cổng quản trị trên loopback.

## Cập nhật

Trong Settings, **Update this app automatically** điều khiển việc cập nhật Launcher hoặc Web Panel. Ứng dụng kiểm tra khi mở và mỗi 10 phút. Trên Windows, nếu đang chạy, phiên bản mới có hiệu lực khi mở lại. Dịch vụ Linux chờ hết người chơi rồi lưu thế giới và khởi động lại khi cập nhật ứng dụng. **Update before starting** kiểm tra tệp game khi Start hoặc Restart. Cả hai tùy chọn mặc định bật.

Kho này chỉ chứa bản phân phối. Bạn có thể xem dung lượng và SHA-256 trong [server-manifest.json](server-manifest.json).
