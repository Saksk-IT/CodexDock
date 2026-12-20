# CodexDock for macOS · Apple Silicon

[返回首页](../README.md) · [macOS 构建记录](https://github.com/Saksk-IT/CodexDock/actions/workflows/macos.yml) · [Windows 使用手册](使用手册.md)

适用于 **M 系列 Mac，macOS 14 或更高版本**。工作台和启动程序都使用原生 arm64。请自行安装含 Codex 的 ChatGPT 桌面应用、旧版 Codex 桌面应用或 Codex CLI。只使用终端时可以单独安装 CLI。

应用支持新建和编辑实例、选择项目、启动和定位桌面窗口、打开系统终端以及使用 `codex resume` 选择历史会话。登录由官方客户端完成。Windows 版的账号库、内置授权窗口、额度监控、自动换号恢复、代理管理和自动更新尚未移植。Intel 和通用二进制包不在本次构建范围内。

## 安装和第一次启动

1. 登录 GitHub，在 [macOS CI](https://github.com/Saksk-IT/CodexDock/actions/workflows/macos.yml) 中选择所需分支上成功的 **push** 记录。下载 **Artifacts** 中的 `CodexDock-macos-arm64`。构建产物保留 14 天。
2. 解开 GitHub 外层压缩包。保留内层 ZIP 和旁边的校验文件，在该目录执行 `shasum -a 256 -c CodexDock-macos-arm64-*.zip.sha256`。校验通过后，使用访达解开内层 ZIP，把 `CodexDock.app` 移入“应用程序”。
3. CI 包只使用 ad hoc 临时签名，没有 Developer ID 签名或 Apple 公证。若系统拦截首次打开，请先核实来源，参阅 [Apple 的安全打开指引](https://support.apple.com/zh-cn/102445)，也可在自己的 Mac 上从源码构建。
4. 点击 **新建实例**，填写名称并按需选择项目。选择 **启动桌面版** 或 **启动 CLI**，在新窗口登录。不同账号请逐个完成登录。再次打开工作台时，用 **显示窗口** 定位运行中的实例，用 **⌘R** 刷新。
5. 点击 **恢复会话** 会在系统终端为当前实例运行 `codex resume`。它使用该实例的工作目录和登录状态。关闭工作台后，已经打开的客户端可以继续运行。

## ChatGPT、Codex 与 Skydive

桌面模式依次检查 `/Applications` 与 `~/Applications`，每处优先查找 `ChatGPT.app`，再找 `Codex.app`。程序读取 `Contents/Info.plist`，要求应用标识为 `com.openai.codex`，主程序为 ChatGPT 或 Codex，并在启动前校验 OpenAI 签名。ChatGPT Classic 和辅助应用不会被选为桌面入口。识别依据见 [Codex 的 macOS 启动实现](https://github.com/openai/codex/blob/main/codex-rs/cli/src/desktop_app/mac.rs)。

**CLI 查找顺序**　先使用明确选择的程序，其次查找所选桌面包内的 `Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex` 和 `Contents/Resources/codex`。然后查找 `/opt/homebrew/bin`、`/usr/local/bin`、`~/.local/bin`、`~/.cargo/bin` 及 PATH 中的绝对目录。每次启动重新查找，兼容安装位置或应用名变化。

如客户端安装在其他位置，打开工作台齿轮菜单或按 **⌘,** 选择桌面应用包或可信的 CLI 可执行文件。可按 **恢复自动** 清除选择。从终端运行时也可设置 `CODEXDOCK_DESKTOP` 和 `CODEXDOCK_CLI`，均需使用绝对路径。工作台中保存的选择优先。路径失效时请重新选择，避免误用另一个客户端。

**使用 Skydive**　先从工作台启动所需实例，再点 ChatGPT 侧栏底部的 Skydive。切换实例时先从程序坞退出原来的 Skydive。Mac 需要 macOS 26 或更高版本，还需满足账号资格与系统权限要求，详见 [OpenAI 的 Skydive 指南](https://help.openai.com/en/articles/20001745-using-skydive-on-mac-and-windows)。CodexDock 让 ChatGPT 管理配套程序和设置连接，不直接运行嵌套的 Skydive.app。

## 实例数据

数据根目录为 `~/Library/Application Support/CodexDock/`。目录名使用固定 UUID，修改实例名称不会移动资料。

| 相对路径 | 用途 |
| --- | --- |
| `instances.json` | 实例的编号、名称和可选的项目路径 |
| `instances/<UUID>/` | 独立的 `CODEX_HOME`，供同一实例的桌面和 CLI 使用 |
| `instances/<UUID>/desktop/` | 同时传给 `CODEX_ELECTRON_USER_DATA_PATH` 和 `--user-data-dir` |
| `instances/<UUID>/skydive/tasks/` | 由客户端管理的 Skydive 任务数据，启动前检查目录与数据库重定向 |
| `workspaces/<UUID>/` | 未选择项目时使用的默认工作目录 |

工作台不会复制默认 `~/.codex` 的登录文件，也不会导入 Windows DPAPI 数据。实例目录可能包含敏感凭据，切勿公开。若提示重定向，先退出相关客户端并备份，检查目录链接和硬链接，避免两个实例写入同一任务库。若选中的项目位于离线卷，请先挂载或重新选择项目。

## 在 M 系列 Mac 上构建

准备 Xcode 命令行工具和通过 rustup 安装的稳定版 Rust。在原生 arm64 终端进入仓库根目录，执行以下命令。

```bash
rustup target add aarch64-apple-darwin
cargo test --locked --target aarch64-apple-darwin
bash scripts/build-macos.sh
```

脚本从 Cargo.toml 读取版本，在 `dist/` 生成 `CodexDock-macos-arm64-<版本>.zip` 和 `.sha256`。它会运行 [解压后验收](../scripts/test-macos.sh)，核对两个 Mach-O 的架构、签名、空工作台和双实例界面、CLI 启动与恢复。Rust 测试还会用本地临时应用验证 LaunchServices 双实例分发。测试使用临时目录和模拟客户端，无须真实登录。构建不会上传正式版或改动 Windows 更新清单。

对外分发时，在持有 Developer ID Application 证书的 Mac 上设置 `MACOS_SIGN_IDENTITY` 和已配置的钥匙串公证配置名 `MACOS_NOTARY_PROFILE`，运行 `bash scripts/build-macos.sh --distribution`。脚本为两个程序启用强化运行时和安全时间戳，先验收再提交 Apple 公证，装订票据并运行 Gatekeeper 检查。任何步骤失败都会中止，不能用默认 CI 构建替代正式分发包。脚本不会创建 GitHub Release。

CI 在 macOS 15 和 26 的 Apple Silicon 运行器上分别构建并验收，只上传 macOS 15 构建的应用包。若要复核真实客户端，请保留原有窗口，新建两个测试实例，分别启动并登录，确认各自的工作目录、窗口切换及重开后的会话归属。可用 Skydive 时依次从两个实例的侧栏打开，核对任务历史。测试后从对应客户端退出，保留需要的资料。
