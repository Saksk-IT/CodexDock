# CodexDock 项目规则

开工或恢复时先读 [CLAUDE.md](CLAUDE.md)，检查本地 `git status -sb`、`git worktree list` 和近期提交。保留其他工作区及其改动。只咨询或只出方案时保持只读。

- 在独立 worktree 和 `codex/<功能名>` 分支开发，按实际改动本地提交。Issue、PR、看板、交接和 CI 都是可选项。无需等待 GitHub。
- 用 `.\test.ps1` 验证。获准合并时运行 `.\merge.ps1`，获准合并并发布时直接运行 `.\release.ps1`。自动递增补丁版本，用户明确指定时加 `-Version`。
- 本机成功后再同步 GitHub。出现中断先检查本地发布记录，已有签名包用 `.\release.ps1 -Retry`，无需重发新版本。分别报告本机、推送、公开下载和升级结果。
- 不上传私钥、备份、账号、凭据、个人路径或未脱敏记录。不强推，不移动正式标签，不使用共享发布目录。
