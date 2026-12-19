# CodexDock 0.2.0

Windows x64 免安装版。双击 `dist\CodexDock.exe` 打开工作台。管理账号资料和导入、导出 JSON 可离线完成。验证登录、查询额度、唤醒和测试需要本机 Codex 客户端以及可用的网络。桌面模式还需要安装 Codex 桌面版。

## 从 Cockpit Tools 迁移

1. 在原项目中选择自己的 Codex 账号，使用 **Cockpit Tools** 格式导出 JSON。需要迁移备注等附加信息时，导出时一并勾选。
2. 在 CodexDock 打开 **账号库 → 添加账号 → JSON / 本机账号 → 选择文件**。可一次选多个文件，选好直接入库。导入不会改写源文件、启动浏览器、请求授权或查询额度。
3. 携带登录信息的账号会显示「已导入」。可在账号库点 **刷新验证**，也可以直接在工作台选给实例。验证通过后才更换绑定。只有邮箱的记录显示「待授权」。登录已失效时需要本人重新授权。
4. 换电脑时，在 **账号库** 勾选需要迁移的账号，再点 **导出 JSON**。未勾选时导出当前筛选范围内的全部账号。需要保留备注、密码、2FA 等附加字段时，勾选导出窗口里的私密信息选项。请核对导出数量。

支持 UTF-8 单对象、数组、逐行 JSON、嵌套 `tokens` 的个人或工作区账号，以及 CodexDock 0.1 的资料备份。单文件最多 64 MB、10,000 条记录。当前不接受 API Key 或 Agent Identity。导出按 Cockpit Tools 字段格式重新生成，缩进、字段顺序可能变化。登录信息刷新后导出当前版本。

重复导入按邮箱和工作区识别。同邮箱的不同工作区可以分别保留，同一身份同时只能绑定一个实例。更新正在运行的实例所用的登录信息前，先停止该实例。

## 本机数据

**导出的 JSON 含明文登录信息。** 即使没有勾选私密信息，文件也可能用于登录。请自行保管，勿发送到聊天、上传到公共目录或提交到代码仓库。

- `%LOCALAPPDATA%\CodexDock\codexdock.sqlite3` 保存账号资料、实例、设置和任务记录。邮箱、标签和备注等资料可直接读取。导入后尚未使用的登录信息及受保护的扩展字段使用当前 Windows 用户的 DPAPI 加密。
- 首次刷新或使用时，登录信息交给独立的 `profiles\<账号 ID>\auth.json`，此文件可能含明文。删除账号卡片会保留磁盘上的工作目录。换电脑请使用 JSON 导出和导入，单独复制 EXE 不会带走账号。
- 可用 `CODEXDOCK_CLI` 和 `CODEXDOCK_DESKTOP` 分别指定本机官方命令行程序与桌面程序的绝对路径。

## 使用范围

额度达到阈值时，工作台提醒并推荐候选账号，切换由本人确认。续跑提示词仅保存在本机。唤醒和测试经确认后会发送实际请求，可能使用账号额度。

## 从源码构建

在 Windows PowerShell 中运行以下命令。脚本优先使用项目内的 Rust GNU 工具链和 MinGW。使用系统工具链时需配置对应的 Windows 链接器和资源编译器。

```powershell
.\dev.ps1 test --locked
.\dev.ps1 clippy --all-targets --locked '--' '-D' warnings
.\dev.ps1 build --release --locked
```

默认构建产物位于 `target\release\codexdock.exe`。如需运行完整兼容性测试，请准备本机 Codex CLI、可直接导入 TypeScript 的 Node.js 和 [NOTICE.md](NOTICE.md) 所列版本的源码目录 `.reference\cockpit-tools`，再运行 `.\dev.ps1 test --locked '--' --include-ignored`。测试使用临时账号目录和虚构数据。

上游项目、移植范围和许可证见 [NOTICE.md](NOTICE.md)。
