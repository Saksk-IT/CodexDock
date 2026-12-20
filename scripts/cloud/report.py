"""Write one idempotent release receipt to the matching task and merged PR."""
import os
import re

import signer
from core import RELEASES, REPO, api, require


def receipt(body, note):
    body = body or ""
    start, end = "<!-- dock-release -->", "<!-- /dock-release -->"
    section = f"{start}\n{note}\n{end}"
    if start in body or end in body:
        require(body.count(start) == body.count(end) == 1 and body.index(start) < body.index(end),
                "Ambiguous receipt")
        return body[:body.index(start)] + section + body[body.index(end) + len(end):]
    return body.rstrip() + "\n\n" + section


def report():
    mode, sha, v, _, issue = signer.context()
    require(mode == "publish" and issue, "Missing task")
    signer.check_issue(issue, sha)
    ok = os.environ["DOCK_RESULT"] == "success"
    path = f"issues/{issue}"
    task = api(path)
    if task["state"] == "closed" and not ok:
        print("Preserving a previously closed task")
        return
    pr = next(p for p in api(f"commits/{sha}/pulls") if p["merge_commit_sha"] == sha
              and p["merged_at"] and p["base"]["ref"] == "main" and p["head"]["repo"]
              and p["head"]["repo"]["full_name"] == REPO
              and re.fullmatch(f"codex/{issue}(-[a-z0-9-]+)?", p["head"]["ref"]))
    run = int(os.environ["GITHUB_RUN_ID"])
    url = f"https://github.com/{REPO}/actions/runs/{run}"
    status = "已发布" if ok else "阻塞"
    note = (f"**[v{v}]({RELEASES}/tag/v{v}) 已发布**，匿名下载、验签、旧版副本升级及备份验收通过。"
            if ok else f"**v{v} 发布或验收中断**，请核对草稿和正式版后续跑。")
    note += f"\n\n提交 `{sha}` · [Actions 验收记录]({url})"
    pr_path = f"pulls/{int(pr['number'])}"
    pr_body = receipt(api(pr_path)["body"], note)
    api(pr_path, "PATCH", {"body": pr_body})
    labels = [item["name"] for item in task["labels"] if not item["name"].startswith("状态/")]
    labels.append("状态/" + status)
    state = "closed" if ok else "open"
    api(path, "PATCH", dict(body=receipt(task["body"], note), state=state, labels=labels))
    result = api(path)
    require(result["state"] == state and labels[-1] in [item["name"] for item in result["labels"]]
            and url in result["body"] and url in api(pr_path)["body"], "Receipt read-back failed")


if __name__ == "__main__":
    report()
