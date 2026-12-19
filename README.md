# CodexDock

Windows x64 上的 Codex 多实例工作台。用一个窗口启动独立的桌面版或 CLI 实例，查看各自的账号、剩余额度与会话进度。

[**下载 Windows 免安装版**](https://github.com/Saksk-IT/CodexDock/releases/latest) · [使用手册](docs/使用手册.md) · [历史版本](https://github.com/Saksk-IT/CodexDock/releases) · [反馈问题](https://github.com/Saksk-IT/CodexDock/issues/new/choose)

[![Windows CI](https://github.com/Saksk-IT/CodexDock/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Saksk-IT/CodexDock/actions/workflows/ci.yml)

![工作台展示三个彼此独立的实例及各自的额度和用量](docs/images/workspace.png)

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
| 管理账号 | 批量导入、验证和测试，按标签筛选，回看历史回复 |
| 处理任务中断 | 先开启提醒，再按需启用单会话或跨项目恢复，查看等待原因与恢复日志 |
| 选择网络 | 按账号或实例分配代理，按需安装独立的 Mihomo 内核 |
| 获取更新 | 从 GitHub Releases 检查正式版，验证签名和文件后再更新 |

<details>
<summary>查看账号、会话恢复与代理界面（使用虚构测试数据）</summary>

![账号库](docs/images/accounts.png)
![恢复条件](docs/images/recovery.png)
![跨项目恢复进度](docs/images/progress.png)
![代理节点选路](docs/images/proxy.png)

</details>

## 数据与使用范围

账号和实例资料保存在本机。**导出的 JSON 可能含可直接登录的明文凭据**，请勿公开上传。跨账号恢复会通过接替账号发送原会话上下文和提示词。恢复、唤醒和测试会发出真实请求，可能消耗额度。

[数据存放与备份](docs/使用手册.md#本机数据) · [从旧版升级](docs/使用手册.md#自动更新) · [从源码构建与贡献](CONTRIBUTING.md)

## 署名与许可

CodexDock 是独立项目，部分代码改编自 [Cockpit Tools](https://github.com/jlcodes99/cockpit-tools)，沿用 [CC BY-NC-SA 4.0](LICENSE)。请参阅[署名、移植范围与第三方组件](NOTICE.md)。OpenAI 未参与本项目发布。
