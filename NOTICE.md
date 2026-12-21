# CodexDock 0.5.1 署名与改动

CodexDock 移植并改编了 jlcodes99 及贡献者的 [Cockpit Tools](https://github.com/jlcodes99/cockpit-tools/tree/d62beb45f1e4376b00e54615595e9ec087fa0d02) 中的部分代码。上游版本为 `d62beb45f1e4376b00e54615595e9ec087fa0d02`。本项目沿用 [CC BY-NC-SA 4.0 署名－非商业性使用－相同方式共享](https://creativecommons.org/licenses/by-nc-sa/4.0/deed.zh-hans)。其他依赖遵循各自的许可证。

| 本项目 | 上游文件及主要改动 |
| --- | --- |
| macOS 运行中切号及续跑 | 参考同一上游版本的 `src-tauri/src/commands/codex_active_switch.rs`、`src-tauri/src/modules/codex_app_enhancements/session_activity.js` 和 `session_resume.js`。沿用倒计时、关闭时段核验和等待桌面自行恢复的逻辑。结合本机私有连接、项目权限、退出记录和逐轮防重，只处理明确授权的原桌面任务。 |
| `src/launch/native.js`、`src/launch/bridge.rs`、`src/launch/batch/` | 参考 `src-tauri/src/modules/codex_app_enhancements/` 中的 `session_rpc.js`、`session_activity.js`、`session_resume.js` 和 `codex_app_injection_resume.rs`，改编本机桌面服务连接、活动检查和原轮次复核。使用 Windows 实例专用管道，增加跨项目额度中断检测、加密清单、并行调度和单轮停止。 |
| `src/forms.rs`、`src/upstream.rs`、`crates/core/src/upstream.rs`、`crates/core/src/preview.rs`、`src/preview.rs`、`src/preview/` | 参考 `src/components/codex/pelican/{PelicanSetup.tsx,pelicanPreviewDocument.ts}` 和 `src-tauri/src/modules/{codex_wakeup,codex_pelican,codex_pelican_transport}.rs`，改编测智预设、输出要求、文档提取及预览隔离策略。使用本地 CLI 参数、原生选择控件和独立的 WebView2 内存页面。 |
| `src/auth/oauth.rs`、`src/auth/loopback.rs` | 参考 `src-tauri/src/modules/codex_oauth.rs` 中的授权参数和 [Codex 本机回调服务](https://github.com/openai/codex/blob/main/codex-rs/login/src/server.rs) 的回调地址。由 CodexDock 独立管理每次授权的 PKCE 校验、回调分发和取消操作。 |
| `src/proxy.rs`、`crates/core/src/nodes.rs`、`src/proxy/`、`src/app/proxies.rs` | 参考 `src-tauri/src/modules/` 下的 `codex_proxy_engine.rs`、`codex_proxy_engine_process.rs`、`codex_proxy_mihomo.rs` 和 `sidecars/mihomo/upstream-assets.json` 的内核管理与资产校验。增加本地 YAML 节点库、账号与实例独立分配、Windows 进程生命周期和回环端口校验。 |
| `src/store/binding.rs`、`src/launch/state.rs`、`src/transfer.rs` | 参考 `src-tauri/src/commands/codex_instance_profile_switch.rs`、`src-tauri/src/modules/` 下的 `codex_account_projection.rs`、`codex_local_project_recovery/account_state.rs`、`ssh_server_identity.rs` 和 `ssh_server_desktop_state.rs`，改编固定实例目录、登录交接与本地项目视图继承。增加 SQLite 中断恢复和本地会话导航。 |
| `src/launch.rs`、`src/launch/package.rs` | 参考 `src-tauri/src/modules/process_codex_windows_launch.rs`、`process_codex_package_launcher.rs` 和 `process_codex_launch_confirmation.rs` 改编 Windows 商店包激活、清单解析、独立目录、启动回执和主进程确认，使用 Win32 查询当前用户注册及包身份，适配本项目单文件程序和异步界面。 |
| `src/upstream.rs`、`crates/core/src/upstream.rs` | 使用 `crates/cockpit-core/src/models/{instance,codex}.rs` 和 `crates/cockpit-core/src/modules/codex_quota.rs` 的实例、额度模型及换算逻辑，适配本地 Codex 协议。移植 `src-tauri/src/modules/{process_codex_runtime,process_codex_windows_launch}.rs` 的启动参数逻辑和 `src/types/codexPelican.ts` 的测试提示词。 |
| `crates/core/src/credits.rs` | 从 `src-tauri/src/modules/codex_quota.rs` 等文件提取重置卡和有效期解析，改为读取本地客户端的响应。 |
| `crates/core/src/portable.rs` | 从 `src-tauri/src/models/codex.rs` 及 `src-tauri/src/modules/` 下的 `codex_account_storage_locks.rs`、`codex_account_index.rs`、`codex_account_import.rs` 提取账号字段、工作区、标签、分组和逐行 JSON 解析，适配本地数据模型。 |
| `src/transfer.rs`、`src/codex.rs`、`src/app.rs` | 参考同目录中的 `codex_account_mutations_quota.rs`、`codex_account_token_refresh.rs`、`codex_account_projection.rs`、`codex_oauth.rs` 和 `src/utils/codexExportFormats.ts` 移植文件导入、重复账号匹配、登录目录写入、过期检查与导出。增加 Windows 数据保护、SQLite 事务及本地 Codex 客户端适配。 |

内置授权浏览器通过 [webview2-com](https://github.com/wravery/webview2-rs) 调用 Microsoft Edge WebView2，程序包含 Microsoft WebView2 SDK 加载器。WebView2 的 Microsoft Defender SmartScreen 保护可能收集信息并发送给 Microsoft，详见 [WebView2 数据与隐私](https://learn.microsoft.com/microsoft-edge/webview2/concepts/data-privacy) 和 [Microsoft 隐私声明](https://privacy.microsoft.com/privacystatement)。

[Mihomo](https://github.com/MetaCubeX/mihomo/tree/v1.19.33) 由 MetaCubeX 及贡献者开发。CodexDock 的发布程序不含 Mihomo。用户可按需从[上游发布页](https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.33)下载安装，或选择官方 ZIP 安装。独立运行的内核遵循[上游许可证](https://github.com/MetaCubeX/mihomo/blob/v1.19.33/LICENSE)。

Windows 版使用 Win32 和 Direct2D 实现桌面界面，独立维护本地账号库与实例绑定。macOS 版使用 SwiftUI 和 Rust，复用启动环境、主进程识别和任务目录检查。应用包识别、签名要求和项目链接参考 [OpenAI Codex 的 macOS 启动逻辑](https://github.com/openai/codex/blob/main/codex-rs/cli/src/desktop_app/mac.rs)。macOS 包不含 WebView2、Mihomo 或 OpenAI 客户端。原项目和 OpenAI 均未参与此版本的发布。
