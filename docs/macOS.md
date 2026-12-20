# CodexDock for macOS · Apple Silicon

[返回首页](../README.md) · [macOS 构建记录](https://github.com/Saksk-IT/CodexDock/actions/workflows/macos.yml) · [Windows 使用手册](使用手册.md)

适用于 **M 系列 Mac，macOS 14 或更高版本**。工作台和启动程序都使用原生 arm64。请自行安装含 Codex 的 ChatGPT 桌面应用、旧版 Codex 桌面应用或 Codex CLI。只使用终端时可以单独安装 CLI。

工作台使用 SwiftUI 和 AppKit，包含账号库、实例管理、额度提醒、会话记录、批量任务和代理管理。授权、额度和会话功能需要兼容的 Codex CLI。仅安装桌面版时，工作台会先查找应用包自带的 CLI。

## 安装和第一次启动

1. 在[发布页](https://github.com/Saksk-IT/CodexDock/releases)查找同版本的 `CodexDock-macos-arm64-<版本>.dmg` 和 `.dmg.sha256`。也可使用 ZIP 与对应校验文件。需要分支构建时，登录 GitHub 并从 [macOS 构建记录](https://github.com/Saksk-IT/CodexDock/actions/workflows/macos.yml)下载对应提交的 `CodexDock-macos-arm64`，解开外层压缩包。分支产物保留 14 天。
2. 在下载目录执行 `shasum -a 256 -c CodexDock-macos-arm64-*.dmg.sha256`。使用 ZIP 时将命令中的 `.dmg` 换成 `.zip`。确认校验通过后，打开磁盘映像，将应用拖到“应用程序”并推出磁盘。ZIP 用户可用访达解压后移动应用。
3. 分支包采用 ad hoc 临时签名，未经过 Developer ID 签名和 Apple 公证。若系统拦截，请先核实来源，参阅 [Apple 的安全打开指引](https://support.apple.com/zh-cn/102445)，也可在自己的 Mac 上从源码构建。
4. 按 **⌘N** 新建实例，填写名称并按需选择项目。在 **账号与额度 → 授权** 中选择浏览器或终端登录，也可启动桌面版后登录。不同账号请逐个完成授权。已有登录时，点 **刷新额度** 核对实际邮箱和工作区。
5. 选 **显示窗口** 定位已运行的桌面实例。切换项目或代理后，先保存工作，再选 **退出或重启…**。只有原进程正常退出才会重启。工作台关闭后，已打开的客户端可以继续运行。

升级时先退出 CodexDock，替换“应用程序”里的同名应用，保留下方列出的数据目录。**设置 → 关于与更新** 可手动检查更新，也可开启启动时及每小时检查。检查仅识别同时带有 arm64 安装包和校验文件的正式版本，下载和替换应用由用户确认并完成。

## 账号库和数据迁移

按 **⌘1** 打开账号库。可以搜索名称、邮箱、分组和备注，筛选待登录、低额度、降智标记或归档状态，按重置时间和剩余额度排序。归档保留本机资料，在“已归档”中可恢复。右键侧栏实例可置顶。

- **导入 → 账号文件** 支持多选自己的 `auth.json`、兼容的账号 JSON 和 JSONL。每批最多 100 个文件、500 条记录，合计 32 MB。整批通过格式检查后才建目录。重复授权会跳过，已有登录文件不会被覆盖。导入完成后请刷新额度，核对实际身份。
- **导入 → 邮箱清单** 每行一个邮箱，最多 500 行，每个地址不超过 64 个字符。空行和重复项自动跳过。格式错误时会保留输入并提示行号。仅有邮箱的记录会创建待登录实例，请逐个授权。不要粘贴密码或验证码。
- **导出所选** 仅支持有完整本机文件授权的实例。导出会创建权限为 `0600` 的新 JSON 文件。**文件内含明文登录凭据**，请存入私密位置，避免通过聊天、公共网盘或代码仓库传输。导出不含会话和项目文件。
- **授权 → 与其他实例互换账号** 只交换两个实例的文件登录，历史会话、项目、桌面缓存仍留在原实例。新账号可以接触该实例的本机资料。请先确认访问范围，关闭两边的桌面版、CLI 和 Skydive，并在 10 分钟内刷新两边的额度。归档、标记降智、正在运行任务、仅使用钥匙串或无法核对身份的实例不能互换。

## 额度、会话和网络

| 入口 | 操作 |
| --- | --- |
| 账号与额度 | 查看套餐、5 小时和本周额度、重置时间及客户端返回的用量记录。有重置卡时可确认使用，使用后无法撤销。 |
| 设置 → 常规 | 选择菜单栏显示、后台刷新频率和低额度提醒。默认手动刷新。开启后，工作台运行期间按顺序查询已登录且未归档的实例。查询额度不会发送模型消息。 |
| 会话 | 搜索已载入的历史记录，查看对话，按需载入更多。选“恢复”可在原项目或当前实例的项目目录继续，选“终端选择…”可使用 `codex resume`。进行中的会话应先在原窗口处理。 |
| 账号库 → 批量任务 | 刷新后选择账号，可执行自定义测智、鹈鹕测试或提前唤醒。确认后每个符合条件的账号会发送一条真实请求并消耗额度。自定义测试和唤醒最多等待 3 分钟，鹈鹕测试最多 15 分钟。 |
| 代理管理 **⌘2** | 可跟随系统、直连或指定 HTTP 代理，如 `127.0.0.1:7890` 或 `localhost:7890`。端口测试只检查 TCP 连通性。修改后请重启该实例的客户端。 |
| 任务记录 **⌘3** | 查看本次运行的最近 100 条记录，检查失败原因、查看回复或导出诊断。SVG 回复在禁用网页脚本的隔离视图中展示。 |

**⌘R** 刷新实例与客户端状态，**⇧⌘R** 刷新全部未归档实例的额度。拖动分隔线调整侧栏宽度，双击恢复默认宽度。目录旁的箭头会在访达中定位对应项目或客户端，尚未创建的目录会显示灰色箭头。

Mac 端采用系统浏览器和终端完成授权。登录互换与会话恢复由用户确认执行。Windows 的内置授权窗口、密码与验证码便携粘贴板、自动换号续接和代理内核管理仍限 Windows 使用。

## ChatGPT、Codex 与 Skydive

桌面模式依次检查 `/Applications` 与 `~/Applications`，每处优先查找 `ChatGPT.app`，再找 `Codex.app`。程序读取 `Contents/Info.plist`，要求应用标识为 `com.openai.codex`，主程序为 ChatGPT 或 Codex，并在启动前校验 OpenAI 签名。ChatGPT Classic 和辅助应用不会被选为桌面入口。识别依据见 [Codex 的 macOS 启动实现](https://github.com/openai/codex/blob/main/codex-rs/cli/src/desktop_app/mac.rs)。

**CLI 查找顺序**　先使用明确选择的程序，其次查找所选桌面包内的 `Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex` 和 `Contents/Resources/codex`。然后查找 `/opt/homebrew/bin`、`/usr/local/bin`、`~/.local/bin`、`~/.cargo/bin` 及 PATH 中的绝对目录。每次启动重新查找，兼容安装位置或应用名变化。

如客户端安装在其他位置，打开工作台齿轮菜单或按 **⌘,** 选择桌面应用包或可信的 CLI 可执行文件。可按 **恢复自动** 清除选择。从终端运行时也可设置 `CODEXDOCK_DESKTOP` 和 `CODEXDOCK_CLI`，均需使用绝对路径。工作台中保存的选择优先。路径失效时请重新选择，避免误用另一个客户端。

**使用 Skydive**　先从工作台启动所需实例，再点 ChatGPT 侧栏底部的 Skydive。切换实例时先从程序坞退出原来的 Skydive。Mac 需要 macOS 26 或更高版本，还需满足账号资格与系统权限要求，详见 [OpenAI 的 Skydive 指南](https://help.openai.com/en/articles/20001745-using-skydive-on-mac-and-windows)。CodexDock 让 ChatGPT 管理配套程序和设置连接，不直接运行嵌套的 Skydive.app。

## 实例数据

数据根目录为 `~/Library/Application Support/CodexDock/`。目录名使用固定 UUID，修改实例名称不会移动资料。

| 相对路径 | 用途 |
| --- | --- |
| `instances.json` | 实例编号、名称、项目路径、分组、备注、代理和标记，旧版实例会使用默认选项 |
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

脚本从 `Cargo.toml` 读取版本，在 `dist/` 生成同版本的 DMG、ZIP 和各自的 SHA-256 校验文件。它会运行[解压后验收](../scripts/test-macos.sh)，核对两个 Mach-O 的架构和签名，在临时目录中用模拟客户端检查双实例、授权、会话、批量导入和导出权限。脚本还会只读挂载 DMG，对比两份应用中的可执行文件，并从磁盘映像启动自检。Rust 测试使用本地临时应用验证 LaunchServices 双实例分发。全程无须真实账号。

对外分发时，在持有 Developer ID Application 证书的 Mac 上设置 `MACOS_SIGN_IDENTITY` 和已配置的钥匙串公证配置名 `MACOS_NOTARY_PROFILE`，运行 `bash scripts/build-macos.sh --distribution`。脚本为两个程序启用强化运行时和安全时间戳，先验收再提交 Apple 公证，装订票据并运行 Gatekeeper 检查。任何步骤失败都会中止，不能用默认 CI 构建替代正式分发包。脚本不会创建 GitHub Release。

构建后运行 `bash scripts/test-macos-layout.sh` 可复核界面。原生[布局测试](../tests/fixtures/macos-layout.swift)只从 ZIP 读取应用图标和版本信息，使用虚构账号，在 940 × 620 和 800 × 540 两种窗口中测量侧栏分隔线和四个路径按钮的位置。账号库、代理、关于与更新及邮箱导入界面截图保存在 `target/layout/`。工作流覆盖 macOS 15 和 26，仅将 macOS 15 构建的安装包作为下载产物。

复核真实客户端时，请保留原有窗口，新建两个测试实例，分别启动并登录，确认各自的工作目录、窗口切换及重开后的会话归属。可用 Skydive 时依次从两个实例的侧栏打开，核对任务历史。测试后从对应客户端退出，保留需要的资料。
