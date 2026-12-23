# CodexDock

CodexDock 是一款本地多实例工作台，支持 Windows x64 和 [Apple Silicon Mac](docs/macOS.md)。你可以为不同项目分别启动 Codex 桌面版或 CLI，集中管理账号、查看额度，在切换账号后继续原来的会话。Mac 版还可以从独立实例启动 ChatGPT。

[**下载 Mac 版 · M 系列**](https://github.com/Saksk-IT/CodexDock/releases/tag/v0.5.19) · [**下载 Windows 免安装版**](https://github.com/Saksk-IT/CodexDock/releases/tag/v0.5.20) · [使用手册](docs/使用手册.md) · [历史版本](https://github.com/Saksk-IT/CodexDock/releases) · [反馈问题](https://github.com/Saksk-IT/CodexDock/issues/new/choose)

[![Windows CI](https://github.com/Saksk-IT/CodexDock/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Saksk-IT/CodexDock/actions/workflows/ci.yml)

## 特色功能 · 查询 Skydive 额度

无需启动 Skydive，就能查询 Plus 账号的试用额度，包括 **剩余百分比、预计可用分钟数和重置时间**。在 **实例总览** 或 **账号库** 点击 **刷新额度**，结果会显示在 5 小时和本周额度下方。开启自动刷新后，三项额度会一起更新。

从 [Mac 0.5.16](docs/releases/0.5.16.md) 起，也可以从侧栏选中实例，打开 **账号与额度** 查看当前账号的 Skydive 余额。图中账号还剩 **82%**，按[本次试用规则](https://help.openai.com/en/articles/20001753-skydive-holiday-promo)提供的每周 60 分钟估算，还可使用约 **49 分钟**。

[![Mac 实例详情，分别显示 5 小时、本周和 Skydive 剩余额度，以及最近用量](docs/images/macos-quota.png)](docs/images/macos-quota.png)

CodexDock 使用已有的登录文件只读查询。无法核对账号身份或读取试用额度时，页面会显示「暂不可用」。Skydive 余额单独计算，不影响 Codex 额度和自动换号判断。

## macOS · Apple Silicon

支持 macOS 14 及以上的 M 系列 Mac。按 **⌘1** 添加并授权账号，按 **⌘N** 新建实例并绑定账号。切换账号时，项目和会话保留在原实例。要使用 Skydive，请从对应实例的 ChatGPT 侧栏打开。

| 实例总览 ⌘0 | 账号库 ⌘1 |
| --- | --- |
| [![Mac 刷新中的实例总览，显示运行状态、绑定账号和各项额度](docs/images/macos-overview.png)](docs/images/macos-overview.png) | [![Mac 深色模式账号库，对比已绑定和备用账号的试用余额及重置时间](docs/images/macos-library.png)](docs/images/macos-library.png) |
| 定位运行中的窗口，切换账号，或在 **•••** 菜单中重启和退出。 | 按分组、标签和状态筛选账号，对比剩余额度，再选择要绑定的实例。 |

以上 Mac 版截图使用虚构数据，点击可放大。

- **关闭窗口后继续运行**　点红色关闭按钮或按 **⌘W**，定时刷新和自动恢复会按设置继续运行。点程序坞图标或在菜单栏选择 **显示工作台** 可重新打开，按 **⌘Q** 完全退出。
- **代理管理 ⌘2** 可分别配置客户端和后台任务的代理，在「内核与节点」安装 Mihomo 和导入节点。
- **任务记录 ⌘3** 可在「汇总查看」并排对照绘图、标记账号和查看最近标记时间。
- **会话总览 ⌘4** 可跨实例查找会话，在终端恢复选中的项目。**会话恢复 ⌘5** 集中显示各实例的恢复进度、失败原因和待核对的会话。支持提醒、单会话恢复和跨项目并行恢复，自动恢复默认关闭。

手动换号前请保存工作。确认后若退出超时，工作台会强制关闭该实例的桌面版和关联的 Skydive。**账号与额度 → 授权** 支持内置登录页和系统浏览器。可在「本机资料」复制密码和动态验证码。资料以明文保存在当前 Mac 用户的应用数据目录，只有手动迁移旧资料时才会请求钥匙串。

请从[Mac 发布页](https://github.com/Saksk-IT/CodexDock/releases/tag/v0.5.19)选择带有 `macos-arm64` 的 DMG 或 ZIP，并核对同名 SHA-256 文件。当前 Mac 包使用 ad hoc 签名，未经 Apple 公证，首次打开时 macOS 可能拦截。0.5.7 起可在 **设置 → 关于与更新** 开启自动下载、验签并在退出时安装。0.5.17 起，Mac 独立检查签名清单，GitHub API 限流时也能检测更新。安装、升级和本机数据说明见 [macOS 使用指南](docs/macOS.md) 和 [双平台功能对照](docs/平台功能对照.md)。

## Windows 特色功能

| [会话恢复](docs/使用手册.md#自动恢复会话) | [授权便携粘贴板](docs/使用手册.md#授权和后台任务) |
| --- | --- |
| 额度不足时先提醒，也可按需切换可用账号，接着原会话继续。多个项目可以并行恢复，同目录排队显示等待原因。 | 账号、密码、当前 2FA 验证码各有复制按钮。导入相应资料后，验证码在本机每 30 秒更新。最多同时授权 4 个账号，按窗口编号核对。 |
| [![查看跨项目会话恢复进度、排队原因及等待交互的任务](docs/images/progress.png)](docs/images/progress.png) | [![授权便携粘贴板，使用演示账号及虚构密钥](docs/images/authorization.png)](docs/images/authorization.png) |

截图使用虚构数据，点击可放大。跨账号恢复会通过接替账号发送原会话上下文和提示词。复制的内容会进入系统剪贴板，粘贴前请核对登录页面与账号，用完后请及时清空。

## Windows 首次运行

1. 在 [Windows 正式版](https://github.com/Saksk-IT/CodexDock/releases/tag/v0.5.20) 的 **Assets** 中下载 `CodexDock-windows-x86_64-版本号.exe`，放进本机可写目录，双击启动。
2. 在「账号库」中添加自己的账号。在「工作台」点击「新建实例」，绑定账号后选择「启动实例」。
3. 先确认实例可以正常工作，再按需开启任务栏监控、自动恢复或代理。关闭主窗口会收起到托盘，退出时请选择「彻底退出」。

桌面模式需要安装 Codex 桌面版。验证登录、查询额度及执行任务需要相应的 Codex 客户端及网络。内置登录使用 [WebView2 运行时](https://developer.microsoft.com/microsoft-edge/webview2/)。

## 能做什么

| 场景 | 使用方式 |
| --- | --- |
| 并行开发 | 给不同项目创建独立实例，分别保留运行环境、账号与登录状态 |
| 查看用量 | 在工作台或任务栏查看五小时和每周额度、消耗趋势及会话状态 |
| Skydive 试用额度 | 在账号库或实例总览查看 Plus 账号的剩余百分比、预计分钟数和重置时间，点击该行的刷新图标即可更新 |
| 管理账号 | 批量导入、验证和测试，按降智标记或标签筛选，按 5 小时额度重置倒计时排序，回看历史回复 |
| 处理任务中断 | 先开启提醒，再按需启用单会话或跨项目恢复，查看等待原因与恢复日志 |
| 选择网络 | 按账号或实例分配代理，按需安装独立的 Mihomo 内核 |
| 获取更新 | 从 GitHub Releases 检查正式版，验证签名和文件后再更新 |

<details>
<summary>查看账号、会话恢复与代理界面（使用虚构测试数据）</summary>

![多实例工作台](docs/images/workspace.png)
![账号库](docs/images/accounts.png)
![恢复条件](docs/images/recovery.png)
![代理节点选路](docs/images/proxy.png)

</details>

## 数据与使用范围

账号和实例资料保存在本机。**导出的 JSON 可能含可直接登录的明文凭据**，请勿公开上传。恢复、唤醒和测试会发出真实请求，可能消耗额度。

[数据存放与备份](docs/使用手册.md#本机数据) · [从旧版升级](docs/使用手册.md#自动更新) · [从源码构建与贡献](CONTRIBUTING.md)

## 开发与发布

[双平台设计画布](docs/design/README.md) 包含离线交互画布、可编辑的分层稿和窗口尺寸。拉取仓库后，用浏览器打开 `docs/design/CodexDock-画布.html` 即可查看。

用 `.\test.ps1` 验证当前代码，`.\merge.ps1` 测试并合入本地 main。发布时可直接用 `.\release.ps1` 完成测试、合并、本机签名和 GitHub 发布。单独发布 Mac arm64 或 Windows x64 时，分别加 `-MacOnly` 或 `-WindowsOnly`，保留另一端的更新清单。网络中断后用 `.\release.ps1 -Retry` 补传。

[本地开发](docs/开发流程.md) · [换机](docs/多端协作.md) · [密钥迁移与发布](docs/版本发布.md)

## 署名与许可

CodexDock 是独立项目，部分代码改编自 [Cockpit Tools](https://github.com/jlcodes99/cockpit-tools)，沿用 [CC BY-NC-SA 4.0](LICENSE)。请参阅[署名、移植范围与第三方组件](NOTICE.md)。OpenAI 未参与本项目发布。
