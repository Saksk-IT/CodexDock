# CodexDock 0.3.1

Windows x64 免安装版。双击 `dist\CodexDock.exe` 打开工作台。管理账号资料和导入、导出 JSON 可离线完成。验证登录、查询额度、唤醒和测试需要本机 Codex 客户端以及可用的网络。桌面模式还需要安装 Codex 桌面版。

## 启动和管理实例

工作台先验证绑定账号，再启动独立的 Codex 桌面或 CLI。商店版从当前用户的注册包和应用清单读取桌面入口，用 Windows 的包身份启动，传入独立的 `CODEX_HOME`、`CODEX_ELECTRON_USER_DATA_PATH`、`--user-data-dir` 和项目工作目录。配置沿用账号的 `profiles\<账号 ID>`，桌面缓存放在该目录的 `desktop` 子目录。不会接管默认窗口或 Cockpit Tools 的实例。

- **恢复窗口**　关闭桌面窗口后，如果实例留在后台，点击工作台卡片的「恢复窗口」或左键单击系统托盘中对应的编号。右键单击编号可打开该实例的管理菜单。CodexDock 有独立的蓝色任务栏图标。
- **停止和重启**　运行中的卡片底部可直接点击「停止」或「重启」。停止保留账号绑定，重启会先核验账号，再等待旧进程退出并重新启动。关闭 CodexDock 本身会保留已运行的实例。
- **请先保存工作**　确认停止、重启或切换账号后，管理器会请求关闭目标窗口。如果桌面版只退到托盘，管理器会核对独立目录、程序路径、商店包身份、PID 和创建时间，再强制结束该实例的后台主进程。发现可见的确认对话框、进程身份不符或无法确认退出时会中止操作。

## 临时文本导入

进入 **账号库 → 添加账号 → 临时文本导入**。每行填写一个账号，以下两种格式可以混用。

```text
example@example.com
another@example.com----示例密码----示例2FA密钥
```

使用四个半角短横线分隔字段。密码中可以有 `@`、`#` 等字符。格式错误会显示行号，整批暂不写入。新账号进入待授权状态，仍需本人通过 OAuth 授权。密码和 2FA 密钥使用当前 Windows 用户的 DPAPI 加密保存，仅在导出时勾选私密信息后才随 JSON 导出。只补充私密字段不会替换已验证的登录状态。

## 自动更新

右上角设置中可以调整更新源、开关自动更新、手动检查或重启安装。默认在打开程序时及每小时后台检查，下载并校验新版后，在正常关闭 CodexDock 时安装。关闭自动更新后可以手动检查并选择重启安装。安装只替换当前运行的 EXE，同目录保留旧版 `.bak`，账号库和实例目录不随程序替换。

- 留空使用本机 `%LOCALAPPDATA%\CodexDock\releases`。共享目录可填 `\\server\software\CodexDock`，HTTPS 可填发布目录的地址或指向其 `latest.json` 的地址。
- 更新源需要同时提供 `latest.json` 和对应版本的 `CodexDock-windows-x86_64-<版本号>.exe`。程序校验 Ed25519 清单签名、适用平台、版本、大小和 SHA-256。网络或校验失败时继续使用当前版本。
- 0.2.0 及更早版本首次升级需替换 EXE。之后在发布电脑提高 `Cargo.toml` 中的版本并执行 `.\release.ps1` 即可发布到本机目录。可用 `.\release.ps1 -Directory '\\server\software\CodexDock'` 指向共享目录，或把生成的两个文件部署到 HTTPS 服务，清单最后上传。
- 客户端只内置 `assets/update.pub` 公钥。发布密钥在发布电脑的 `%LOCALAPPDATA%\CodexDockPublisher\signing-key.dpapi`，由原 Windows 用户保管，请勿随软件分发。只有创建独立发行渠道时才应在没有既有密钥和公钥的新副本中执行 `.\dev.ps1 run --locked --example publish '--' init`。更换公钥后旧客户端无法验证新渠道。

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

默认构建产物位于 `target\release\codexdock.exe`。如需运行完整兼容性测试，请准备本机 Codex CLI、可直接导入 TypeScript 的 Node.js 和 [NOTICE.md](NOTICE.md) 所列版本的源码目录 `.reference\cockpit-tools`，再运行 `.\dev.ps1 test --locked '--' --include-ignored`。测试使用临时账号目录和虚构数据。商店窗口实测需要额外将 `CODEXDOCK_TEST_HELPER` 设置为已构建的 CodexDock EXE 的绝对路径。该测试会打开并清理一个空白临时实例。

上游项目、移植范围和许可证见 [NOTICE.md](NOTICE.md)。
