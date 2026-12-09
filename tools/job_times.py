"""查某次 run 里各作业的起止时间与耗时，用来判断 cancelled 是不是超时。"""
import json
import subprocess
import sys
from datetime import datetime

run_id = sys.argv[1]
raw = subprocess.run(
    ["gh", "api", f"repos/DFFurina/RustyNote/actions/runs/{run_id}/jobs"],
    capture_output=True,
    text=True,
    encoding="utf-8",
    errors="replace",
)
d = json.loads(raw.stdout)


def parse(t):
    if not t:
        return None
    return datetime.strptime(t, "%Y-%m-%dT%H:%M:%SZ")


for j in d.get("jobs", []):
    s, e = parse(j.get("started_at")), parse(j.get("completed_at"))
    dur = f"{(e - s).total_seconds():.0f}s" if s and e else "?"
    print(f'{j["name"]:42s} {j["conclusion"] or "running":12s} {dur:>7s}  steps={len(j.get("steps", []))}')
    for st in j.get("steps", []):
        if st.get("conclusion") not in ("success", None):
            print(f'      !! step: {st["name"]}  {st.get("conclusion")}')
