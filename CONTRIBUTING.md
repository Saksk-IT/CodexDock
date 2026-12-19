# 参与开发

提交 Bug 或建议请使用 [Issues](https://github.com/Saksk-IT/CodexDock/issues/new/choose)。请说明系统、芯片与程序版本、复现步骤和预期结果，排除账号文件、代理及个人路径。外部贡献者请从 fork 提交 PR，无需仓库写权限或签名密钥。

## macOS · Apple Silicon

在 M 系列 Mac 上安装 Xcode 命令行工具和稳定版 Rust，运行 `rustup target add aarch64-apple-darwin` 和 `bash scripts/build-macos.sh`。完整应用包包含 SwiftUI 工作台和 Rust 启动程序。直接使用 Cargo 只构建后者。[macOS 指南](docs/macOS.md)列出了测试命令、目录规则和应用包验收步骤。

## Windows x64

维护者与 Agent 开工前阅读[开发流程](docs/开发流程.md)及[多端协作](docs/多端协作.md)。只需本地构建时可直接执行以下命令。推荐使用 Windows x64、Git、PowerShell 7.2 或更高版本、稳定版 Rust GNU 和 MinGW-w64，确保 `cargo`、`gcc`、`windres` 在 PATH 中。也可在有 Windows SDK 的 MSVC 开发者终端构建。未跟踪的 `.tools` 为可选环境。

### 从源码构建

在 Windows PowerShell 中运行以下命令。脚本优先使用项目内的 Rust GNU 工具链和 MinGW。使用系统工具链时需配置对应的 Windows 链接器和资源编译器。

```powershell
.\dev.ps1 test --locked
.\dev.ps1 clippy --all-targets --locked '--' '-D' warnings
.\dev.ps1 build --release --locked
```

默认构建产物位于 `target\release\codexdock.exe`。安装 WebView2 运行时后，可运行 `.\dev.ps1 test --locked auth::browser '--' --include-ignored`，用本地模拟页面验证 Cookie 和本地存储隔离、回调校验及临时目录清理。运行 `.\dev.ps1 test --locked pelican_preview_renders '--' --ignored` 可用临时账号验证鹈鹕网页渲染、切换和历史回看，不发送真实测智请求。

发布器测试使用临时密钥和测试文件。运行 `.\dev.ps1 test --locked --example publish`。正式升级验收使用临时副本，步骤见[版本发布](docs/版本发布.md)。

代理集成测试需先运行 `.\dev.ps1 build --locked`，将 `CODEXDOCK_TEST_HELPER` 指向构建的 CodexDock EXE，`CODEXDOCK_TEST_ZIP` 和 `CODEXDOCK_MIHOMO` 分别指向[官方 ZIP](https://github.com/MetaCubeX/mihomo/releases/download/v1.19.33/mihomo-windows-amd64-v1-v1.19.33.zip) 和解压出的 EXE。三个路径均使用绝对路径。运行 `.\dev.ps1 test --locked proxy:: '--' --include-ignored --test-threads=1`，使用本机模拟节点核对分流、故障处理、账号任务和进程回收。

在已安装商店版 Codex 的电脑上，可用同样的测试环境运行 `.\dev.ps1 test --locked isolated_store_with_proxy '--' --ignored`。测试会打开临时空白实例，检查本机模拟节点收到的 HTTPS 隧道请求，随后关闭该实例。用 `installed_cli_quota_uses_local_proxy` 测试时，官方 CLI 在虚构账号目录中查询额度，本机模拟节点只检查建立隧道的请求。

可选的联网检查需要显式将 `CODEXDOCK_TEST_PROXY_YAML` 指向专用测试 YAML 文件，运行 `.\dev.ps1 test --locked live_yaml_probe_and_unauthenticated_quota '--' --ignored --nocapture`。该测试会逐一通过文件中的节点访问出口检测和 ChatGPT 额度接口，期望获得有效 IP 和未登录时的 HTTP 401 响应。请勿把配置提交到仓库，测试完成后清除此变量。未指定此变量时，测试不会发起这些外部请求。

如需运行完整兼容性测试（含[已发布版本升级验收](docs/版本发布.md)，需准备对应的 `CODEXDOCK_TEST_FROM_VERSION`），除代理测试所需文件外，还需准备本机 Codex CLI、空闲的本机 OAuth 回调端口、可直接导入 TypeScript 的 Node.js 和 [NOTICE.md](NOTICE.md) 所列版本的源码目录 `.reference\cockpit-tools`，再运行 `.\dev.ps1 test --locked '--' --include-ignored --test-threads=1`。测试使用临时账号目录和虚构数据。授权实测仅生成链接并取消，不登录账号。

主要模块、数据流和调试入口见[技术设计](docs/技术设计.md)。上游项目、移植范围和许可证见 [NOTICE.md](NOTICE.md)。
