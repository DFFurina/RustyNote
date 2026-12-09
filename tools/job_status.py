"""列出某次 workflow run 各作业的结论，并标出失败作业。"""
import json
import subprocess
import sys

run_id = sys.argv[1]
raw = subprocess.run(
    ["gh", "api", f"repos/DFFurina/RustyNote/actions/runs/{run_id}/jobs"],
    capture_output=True,
    text=True,
    encoding="utf-8",
    errors="replace",
)
if raw.returncode != 0:
    print("gh 调用失败:", raw.stderr[:400])
    sys.exit(1)

d = json.loads(raw.stdout)
for j in d.get("jobs", []):
    mark = "  " if j["conclusion"] == "success" else "!!"
    print(f'{mark} {j["name"]:42s} {j["conclusion"]}')
