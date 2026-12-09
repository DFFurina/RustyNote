"""列出某 workflow 最近几次 run 的 sha 与结论。"""
import json
import subprocess
import sys

wf = sys.argv[1] if len(sys.argv) > 1 else "CI"
n = sys.argv[2] if len(sys.argv) > 2 else "4"
raw = subprocess.run(
    ["gh", "run", "list", "--workflow", wf, "--limit", n,
     "--json", "databaseId,headSha,conclusion,createdAt"],
    capture_output=True, text=True, encoding="utf-8", errors="replace",
)
if raw.returncode != 0:
    print("gh 失败:", raw.stderr[:300]); sys.exit(1)
for r in json.loads(raw.stdout):
    print(f'{r["headSha"][:7]}  {r["conclusion"] or "running":10s}  {r["createdAt"]}  {r["databaseId"]}')
