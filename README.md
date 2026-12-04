# 轻匣

Windows 10/11 x64 原生工具箱，使用 Rust 和 Win32。双击 EXE 即可运行，所有工具均在本机处理输入。

[下载 Windows 版](https://downloads.msfpswlai.cn/qingxia/latest/QingXia.exe) · [使用指南](site/docs/guide.md) · [GitHub 发布备份](https://github.com/yinzhenCoder/qingxia/releases)

| 工具 | 功能 |
| --- | --- |
| JSON 美化 | 输入或粘贴后自动格式化，显示错误行列和上下文，可跳到出错字符。支持压缩、转义、树视图和最近 10 条记录，保留键顺序、重复键和数字原文。 |
| 时间戳 | 获取当前 Unix 秒和毫秒时间戳，双向转换日期，支持系统本地时区、UTC 和显式时区偏移。 |
| 时间差值 | 输入开始和结束时间，自动计算有符号差值，可切换年、月、日、小时、分钟和秒，支持交换时间与复制数值。 |
| UUID | 批量生成 UUID v4，可选连字符、下划线或无分隔符，可选大写或小写。 |
| 身份证号 | 按中国大陆省份、区县、性别和周岁范围生成 18 位测试样本，每批内部去重。 |
| URL 编解码 | 对 UTF-8 文本进行百分号编解码，支持 URL 组件和表单模式。 |
| JWT 编解码 | 查看三段式 JWT 的 Header 和 Payload，或用 JSON Payload 和密钥生成 HS256 JWT。 |
| Base64 编解码 | 转换 UTF-8 文本，支持标准 Base64 和 URL 安全变体。 |

时间戳自动识别时，忽略正负号，10 位以内按秒，超过 10 位按毫秒。早期的毫秒时间戳可以手动选择单位。日期示例为 `2026-01-01 08:00:00.123`、`2026-01-01T00:00:00Z` 或 `2026-01-01`。

首次打开时间戳页面时，日期输入框会预填当前时间。可以直接编辑，或点击「填入当前时间」按所选时区刷新。

在左下角「设置」中可以选择青绿、靛蓝、暖棕配色，也可以点击「选择颜色」自定义主色。侧栏、按钮和悬浮入口会一起更新，设置会保存到当前 Windows 用户。

在「设置 → 常用工具」点击「上移」或「下移」即可调整侧栏顺序，点击显示状态可隐藏或恢复工具。顺序和显示状态会自动保存。下次启动时打开排序最靠前的可见工具，全部隐藏时打开设置。

开启悬浮球后，最小化或关闭主窗口会收起到悬浮入口。「自动贴边」默认开启，贴边时显示细竖条，鼠标移入展开，移开收回。关闭自动贴边后，悬浮球停在拖放的位置。单击悬浮入口打开轻匣；右键菜单可以关闭悬浮球或退出轻匣。

按 Esc 与点击窗口右上角的 × 效果相同。下拉菜单展开或输入法正在组字时，Esc 优先取消当前操作。

开机启动使用当前 Windows 用户的登录启动项。悬浮球和开机启动初次使用时均关闭。移动或重命名 EXE 后，请在新位置重新开启开机启动。

UUID 和身份证号单批均支持 1–10,000 条。身份证号支持 0–120 周岁，使用 [GB 11643-1999](https://openstd.samr.gov.cn/bzgk/std/newGbInfo?hcno=080D6FBF2BB468F9007657F26D60013E) 校验规则和 [2025 年末区划数据快照](https://github.com/yescallop/areacodes/blob/2da87e7648f0da7e10dea39e8a613107ed3fe273/data/2025.txt)。号码为随机测试样本，请勿用于身份核验。区划快照来自 [民政部国家地名信息库](https://dmfw.mca.gov.cn/XzqhVersionPublish.html)。

JSON 处理在后台执行，树视图按需加载子节点。输入编辑器上限为 16 Mi 个 UTF-16 代码单元，JSON 嵌套上限为 256 层，格式化输出上限为 24 MiB。

停止输入约 400 毫秒后，轻匣自动美化编辑区内的 JSON，并在右侧展示结果。遇到语法错误时会自动滚动至出错字符并选中，文本不完整时定位到末尾。「最近记录」可以恢复成功解析的原始输入。历史以明文保存在当前用户的 `%LOCALAPPDATA%\QingXia\json-history`，去重后最多保留 10 条。

## 更新和留言

从 1.3.0 或更早的版本升级时，先退出旧版并下载新版 EXE。1.4.0 起可在「设置 → 版本与反馈」点击「检查更新」。自动检查默认关闭，开启后在启动时和运行期间每 6 小时检查稳定版，确认后才下载、校验并重启。请把 EXE 放在当前用户可写的位置。

1.5.1 是下载源迁移的待发布版本：更新清单使用 `https://downloads.msfpswlai.cn/qingxia/latest.json`，安装包使用同域名下的版本目录。只有该域名、文件和清单经过部署验收后才能发布这版。1.5.0 及更早版本仍使用旧更新源，无法连接 GitHub 时需要从自有下载入口手动下载一次新版 EXE。新版继续校验文件大小、SHA-256 和 Windows x64 可执行文件格式。

「留言提建议」打开产品站的留言页，维护者可登录管理后台查看。VitePress 产品站、使用指南、SQLite 留言服务、Nginx 和 systemd 配置均包含在本仓库。[产品站部署说明](site/README.md)

## 构建

使用 Rust 1.88 或更新版本和 Windows C++ Build Tools。从项目根目录打开 PowerShell。

```powershell
cargo test --locked
.\build.ps1
```

构建产物为 `dist/QingXia.exe`。使用 GNU 构建时，将 MinGW-w64 的 Binutils 加入 PATH，再执行 `.\build.ps1 -Toolchain 1.93.0-x86_64-pc-windows-gnu`。依赖已缓存时，可追加 `-Offline`。

发布时同步更新 `Cargo.toml`、`Cargo.lock` 和 `app.manifest` 中的版本。推送对应的稳定版标签（如 `v1.4.0`）后，GitHub Actions 会运行测试并发布 EXE、包含大小和 SHA-256 的更新清单，以及可直接部署的产品站压缩包。

仓库变量 `DOWNLOAD_DEPLOY_ENABLED=true` 时，Windows 发布成功后，工作流会下载同批构建产物并调用 `scripts/upload-downloads.sh` 同步自有下载服务器。需要仓库 Secrets `DOWNLOAD_SSH_KEY`、`DOWNLOAD_KNOWN_HOSTS`，以及变量 `DOWNLOAD_SSH_HOST`、`DOWNLOAD_SSH_USER`、可选的 `DOWNLOAD_SSH_PORT`（默认22）。变量和凭据未配置前此同步不启用；启用后同步失败会使该任务失败，不会把 GitHub Release 成功误报为服务器已更新。固定的主机公钥应通过可信渠道核对，不在发布任务中自动信任新主机。

轻匣源码使用 [MIT 许可证](LICENSE)。内置区划表来自上述 CC0 数据快照。
