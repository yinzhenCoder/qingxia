# 轻匣产品站

VitePress 生成产品页和中文文档，Node.js 24+ 提供静态文件、工具留言与管理后台。运行时仅需 Node，数据保存在服务器的 SQLite。桌面工具的输入及历史记录不会传到本站。

## 本地运行

从仓库根目录进入 `site` 后执行：

```sh
npm ci
npm run build
npm test
npm start
```

浏览器打开 `http://127.0.0.1:4173`。默认只绑定本机回环地址。本地请使用这个确切地址，或设置 `SITE_ORIGIN` 与浏览器地址匹配。单独执行 `npm run dev` 可热更新文档；留言联调请使用完整服务。

| 路径 | 用途 |
| --- | --- |
| `/` | 产品与工具入口 |
| `/guide` | 桌面使用说明 |
| `/download` | 跳转至自有下载中心的 `qingxia/latest/QingXia.exe` |
| `/feedback` | 用户留言 |
| `/admin` | 管理员查看留言，最新优先，每页 30 条 |

公开仓库为 [yinzhenCoder/qingxia](https://github.com/yinzhenCoder/qingxia)，GitHub Release 保留发布备份。网站下载默认使用 `https://downloads.msfpswlai.cn/qingxia/latest/QingXia.exe`，下载中心必须已部署并上传校验过的程序，才能启用该入口。当前源码接入不代表服务器文件已经可用。

如需更换文件域名，在服务环境中设置 `DOWNLOAD_ORIGIN`，例如 `https://downloads.example.com`。只接受无路径、凭据、查询参数和尾斜杠的 HTTPS 源地址；产品路径保持 `/qingxia/latest/QingXia.exe`。此设置只改变产品站下载跳转，桌面更新器的受信任域名需在源码中另行修改和验证。

## 部署到 qingxia.msfpswlai.cn

1. 将子域名的 DNS 指向实际主机，为子域名配置 TLS 证书。主站和产品站可使用同一台 Nginx。
2. 完成上面的依赖安装与构建。将 `server.mjs` 和完整的 `docs/.vitepress/dist/` 放入服务器的 `/opt/qingxia/site/`，保留目录结构。运行时无需 `node_modules`。升级站点时使用同一批构建文件，然后重启服务。
3. 创建仅 root 可读的 `/etc/qingxia-site.env`，写入 `ADMIN_PASSWORD=<独立随机密码>`。建议使用密码管理器生成至少 24 位密码。账号固定为 `admin`。未配置密码时后台关闭，少于 16 个字符时服务拒绝启动。修改密码后重启生效。
4. 检查 `deploy/qingxia-site.service` 内 Node 24+ 的绝对路径，将单元放入 `/etc/systemd/system/`，执行 `systemctl daemon-reload` 和 `systemctl enable --now qingxia-site`。systemd 会为 SQLite 创建独立的数据目录。
5. 将 `deploy/nginx.conf` 加入 Nginx 的站点配置，改为实际证书路径，执行 `nginx -t` 后 reload。反代须覆盖 `X-Real-IP`。服务仅在设置 `TRUST_LOCAL_PROXY=1` 且请求来自回环地址时信任此头。若前置 CDN，应先在 Nginx 中正确还原客户端地址。
6. 打开 `https://qingxia.msfpswlai.cn/feedback` 发送一条测试留言，再登录 `https://qingxia.msfpswlai.cn/admin` 确认收到。公开入口只提交，不提供留言列表。

服务以 `DATA_DIR` 指定的目录存储 `feedback.sqlite`（默认 `site/data`）。备份可用 SQLite 在线备份，或停服后复制整个数据目录。数据和密码不应放到静态文件目录或提交到 Git。公网后台应始终经由 HTTPS 访问。

## 主站入口

主站项目可将轻匣加入工具目录，目标使用永久产品页地址：

```html
<a href="https://qingxia.msfpswlai.cn/">轻匣 · Windows 离线工具箱</a>
```
