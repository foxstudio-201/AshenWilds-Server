# Ashen Wilds Server

[Windows Launcher](https://raw.githubusercontent.com/foxstudio-201/AshenWilds-Server/main/windows/ashenwilds-server-launcher.exe) · [Linux Web Panel](https://raw.githubusercontent.com/foxstudio-201/AshenWilds-Server/main/linux/ashenwilds-web-panel)

## Windows

Tải Launcher vào thư mục bạn có quyền ghi, mở ứng dụng rồi nhấn Start. Lần đầu, ứng dụng tải máy chủ và các tệp cần thiết. Những lần sau, ứng dụng kiểm tra SHA-256 và chỉ tải lại tệp thiếu hoặc thay đổi. Thế giới nằm trong `launcher-data/server-runtime/worlds` theo cấu hình mặc định.

## Linux x64

Trên Ubuntu 24.04 x64 có systemd, trỏ hai tên miền về VPS. Tạo bản ghi A cho IPv4 hoặc AAAA cho IPv6 và mở TCP 80, 443. Trình cài hỏi lần lượt tên miền game, tên miền quản trị và địa chỉ VPS để đối chiếu với DNS. Có thể bỏ trống địa chỉ IP. Trình cài dùng Nginx, xin chứng chỉ HTTPS và bật dịch vụ `ashenwilds`. Chạy lệnh đồng nghĩa với việc đồng ý với [điều khoản Let's Encrypt](https://letsencrypt.org/repository/).

```bash
curl -fsSL https://raw.githubusercontent.com/foxstudio-201/AshenWilds-Server/main/install.sh | sudo bash
```

Nếu đã có hai tên miền, bạn có thể truyền thẳng cho trình cài. Thay các giá trị ví dụ bên dưới bằng thông tin của VPS.

```bash
curl -fsSL https://raw.githubusercontent.com/foxstudio-201/AshenWilds-Server/main/install.sh | sudo bash -s -- play.example.org panel.example.org 198.51.100.29
```

Mở địa chỉ HTTPS của bảng quản trị. Dùng `sudo cat /etc/ashenwilds/auth` trên VPS để xem khóa, chỉ nhập phần sau dấu bằng vào ô **Panel access token**. Giữ khóa này riêng cho quản trị viên. Xem trạng thái bằng `systemctl status ashenwilds`. Dữ liệu được lưu trong `/var/lib/ashenwilds/panel-data`. Dừng dịch vụ trước khi sao lưu hoặc khôi phục thế giới.

Trong game Windows, nhập tên miền game, ví dụ `play.example.org`. Máy chủ đã cài qua trình cài dùng WebSocket bảo mật trên cổng 443. Nếu máy chủ chỉ mở UDP, nhập `udp://play.example.org` hoặc `udp://play.example.org:27186`. Địa chỉ IP và tên máy trong mạng nội bộ vẫn dùng UDP. Trên VPS, giữ cổng UDP và cổng quản trị nội bộ ở địa chỉ loopback.

## Quản lý máy chủ

- **Settings** lưu tên miền game, tên miền quản trị và địa chỉ VPS. **Network** hiện địa chỉ đang dùng và bản ghi cần tạo ở nhà cung cấp DNS. Khi đổi tên miền, đợi bản ghi mới có hiệu lực, dừng game trên panel rồi chạy các lệnh trong Network trên VPS để đổi chứng chỉ và cấu hình Nginx. Với bản cài cũ chưa có `/usr/local/sbin/ashenwilds-config`, dừng game, chạy `sudo systemctl stop ashenwilds` rồi dùng lại lệnh cài ở trên. Nếu phải khôi phục, chạy lại với hai tên miền cũ. Giữ các bản ghi DNS cũ đến khi xác nhận kết nối thành công.
- **Performance** hiển thị tốc độ thực, thời gian xử lý lâu nhất, độ trễ khi bắt đầu nhịp, số nhịp quá hạn và ping của từng người chơi. Ở 20 Hz, thời gian dành cho một nhịp là 50 ms. Biểu đồ đánh dấu màu vàng khi máy chủ lỡ hạn.
- **Access** cho phép quản lý danh sách được vào phòng, cấm và bỏ cấm, cấp hoặc thu hồi quyền quản trị. Kiểm tra tên người chơi trước khi xác nhận và xem kết quả trong Console.

## Cập nhật

Trong Settings, **Update this app automatically** điều khiển việc cập nhật Launcher hoặc Web Panel. Ứng dụng kiểm tra khi mở và mỗi 10 phút. Trên Windows, nếu đang chạy, phiên bản mới có hiệu lực khi mở lại. Dịch vụ Linux chờ hết người chơi rồi lưu thế giới và khởi động lại khi cập nhật ứng dụng. **Update before starting** kiểm tra tệp game khi Start hoặc Restart. Cả hai tùy chọn mặc định bật.

Kho này chỉ chứa bản phân phối. Tệp tài nguyên được lưu ở nhánh `resources` và trình cập nhật tự lấy đúng nhánh đó. Bạn có thể xem dung lượng và SHA-256 trong [server-manifest.json](server-manifest.json).

## Quản lý máy chủ

**Files** có ba thư mục. Đưa bản đồ vào **Worlds** rồi nhập đường dẫn như `worlds/Valley.world` trong **Settings**. Đưa dữ liệu bổ sung vào **Mods** và giữ bản sao riêng trong **Backups**. Khi máy chủ đang chạy, chỉ có thể thay đổi tệp trong **Backups**. Hãy dừng máy chủ trước khi tải về thế giới.

Kéo tệp vào khung hoặc nhấn **Browse**. Mỗi tệp tối đa 64 MiB. Tệp trùng tên được giữ nguyên. Chỉ xóa được thư mục rỗng. Với máy chủ cài từ trước, nếu tải tệp lớn hơn 32 KiB bị lỗi 413, cập nhật giới hạn Nginx riêng cho đường dẫn `/api/files/upload` lên `64m` như trong trình cài.

**Console & Chat** hiển thị giờ trên thiết bị của bạn. Cửa sổ đang mở giữ tối đa 500 dòng qua các lần khởi động lại. Mở cửa sổ mới khi máy chủ đã dừng sẽ thấy nhật ký trống. Khi máy chủ đang chạy, cửa sổ mới chỉ nhận các sự kiện của lần chạy đó.

Chọn **Updates** để kiểm tra và tải các tệp còn thiếu hoặc thay đổi. Chờ dấu tích xác nhận trước khi khởi động máy chủ.
