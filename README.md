# CodexDock

CodexDock 是一款本地多实例工作台。Windows x64 正式版支持跨项目会话恢复和授权便携粘贴板。[macOS Apple Silicon](docs/macOS.md) 提供原生账号库、额度监控、会话恢复和代理管理，可从独立实例打开 ChatGPT、Codex 桌面版及 CLI。

[**下载 Mac 版 · M 系列**](https://github.com/Saksk-IT/CodexDock/releases/tag/v0.5.14) · [**下载 Windows 免安装版**](https://github.com/Saksk-IT/CodexDock/releases/latest) · [使用手册](docs/使用手册.md) · [历史版本](https://github.com/Saksk-IT/CodexDock/releases) · [反馈问题](https://github.com/Saksk-IT/CodexDock/issues/new/choose)

[![Windows CI](https://github.com/Saksk-IT/CodexDock/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Saksk-IT/CodexDock/actions/workflows/ci.yml)

## macOS · Apple Silicon

支持 macOS 14 及以上的 M 系列 Mac。用 **⌘1** 在账号库添加、授权和批量管理账号。**⌘N** 单独创建实例，在实例中绑定或切换账号。项目和会话始终保留在原实例。**⌘2** 分别配置客户端和后台任务的代理，**⌘3** 查看任务记录，**⌘4** 跨实例查找会话。在“会话”里可一次选择多个项目，核对后在终端恢复。Skydive 从对应实例的 ChatGPT 侧栏打开。

**实例总览 ⌘0** 集中显示每个实例的绑定账号、运行状态和剩余额度。运行时可定位窗口、从推荐账号中选择并切换，或在 **•••** 菜单中重启和退出。换号前请保存工作，确认后超时会强制关闭该实例的桌面版和关联的 Skydive。在 **账号与额度 → 授权** 打开内置登录页或系统浏览器，可从 **本机资料** 复制密码和动态验证码。资料以明文保存在当前 Mac 用户的应用数据目录，只有自行迁移旧资料时才会请求钥匙串。**代理管理 → 内核与节点** 可安装 Apple Silicon 版 Mihomo 和导入节点。**会话恢复 ⌘5** 默认关闭自动恢复。可为全部或个别实例设置提醒、单会话恢复或跨项目并行恢复。**任务记录 ⌘3 → 汇总查看** 可并排对照绘图、标记账号并查看最近标记时间。

请从[Mac 发布页](https://github.com/Saksk-IT/CodexDock/releases/tag/v0.5.14)选择带有 `macos-arm64` 的 DMG 或 ZIP，并核对同名 SHA-256 文件。当前 Mac 包使用 ad hoc 签名，未经 Apple 公证，首次打开时 macOS 可能拦截。0.5.7 起可在 **设置 → 关于与更新** 开启自动下载、验签并在退出时安装。安装、升级和本机数据说明见 [macOS 使用指南](docs/macOS.md) 和 [双平台功能对照](docs/平台功能对照.md)。

## Windows 特色功能

| [会话恢复](docs/使用手册.md#自动恢复会话) | [授权便携粘贴板](docs/使用手册.md#授权和后台任务) |
| --- | --- |
| 额度不足时先提醒，也可按需切换可用账号，接着原会话继续。多个项目可以并行恢复，同目录排队显示等待原因。 | 账号、密码、当前 2FA 验证码各有复制按钮。导入相应资料后，验证码在本机每 30 秒更新。最多同时授权 4 个账号，按窗口编号核对。 |
| [![查看跨项目会话恢复进度、排队原因及等待交互的任务](docs/images/progress.png)](docs/images/progress.png) | [![授权便携粘贴板，使用演示账号及虚构密钥](docs/images/authorization.png)](docs/images/authorization.png) |

截图使用虚构数据，点击可放大。跨账号恢复会通过接替账号发送原会话上下文和提示词。复制的内容会进入系统剪贴板，粘贴前请核对登录页面与账号，用完后请及时清空。

## 第一次运行

1. 在最新正式版的 **Assets** 中下载 `CodexDock-windows-x86_64-版本号.exe`，放进本机可写目录，双击启动。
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

用 `.\test.ps1` 验证当前代码，`.\merge.ps1` 测试并合入本地 main。发布时可直接用 `.\release.ps1` 完成测试、合并、本机签名和 GitHub 发布。Windows x64 和 Mac arm64 的安装包核对齐全后一起公开。网络中断后用 `.\release.ps1 -Retry` 补传。

[本地开发](docs/开发流程.md) · [换机](docs/多端协作.md) · [密钥迁移与发布](docs/版本发布.md)

## 署名与许可

CodexDock 是独立项目，部分代码改编自 [Cockpit Tools](https://github.com/jlcodes99/cockpit-tools)，沿用 [CC BY-NC-SA 4.0](LICENSE)。请参阅[署名、移植范围与第三方组件](NOTICE.md)。OpenAI 未参与本项目发布。
