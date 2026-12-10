"""对比 UiAction 的变体与 apply_one 真正处理的 arm，找出**会静默落到兜底**的那些。

这是"看着有、按了没反应"的成因：match 里没写的变体不会报错，而是掉进 `_ =>`。
同理也查 AppCmd ↔ 外壳的处理。
"""
import pathlib
import re

CORE = pathlib.Path("crates/app/src/core.rs")
ACTION = pathlib.Path("crates/ui/src/action.rs")
MAIN = pathlib.Path("crates/app/src/main.rs")


def variants_of(path: pathlib.Path, name: str) -> list[str]:
    text = path.read_text(encoding="utf-8")
    m = re.search(rf"pub enum {name}\s*\{{(.*?)\n\}}", text, re.S)
    if not m:
        raise SystemExit(f"找不到 enum {name}")
    body = m.group(1)
    return sorted(set(re.findall(r"^\s{4}([A-Z][A-Za-z0-9_]*)\s*(?:[,(]|\{|\s*$)", body, re.M)))


def body_of(path: pathlib.Path, sig: str) -> str:
    """取某个函数的函数体（按大括号配平）。"""
    text = path.read_text(encoding="utf-8")
    i = text.find(sig)
    if i < 0:
        raise SystemExit(f"找不到 {sig}")
    j = text.index("{", i)
    depth = 0
    for k in range(j, len(text)):
        if text[k] == "{":
            depth += 1
        elif text[k] == "}":
            depth -= 1
            if depth == 0:
                return text[j : k + 1]
    raise SystemExit("大括号没配平")


def handled(body: str, prefix: str) -> set[str]:
    """函数体里出现了哪些 `prefix::Variant`，且后面跟着 arm 的形态。

    三种 arm 形态都要认：`X =>`、`X(...) =>`、**`X { 字段 } =>`**（结构体变体）。
    最后一种最容易漏——第一版正则没带 `{`，于是把
    `AppCmd::CastConnect { device_id, pin } => {...}` 当成了「未处理」，
    报出一个不存在的缺口。**一个会误报的审计脚本比没有更糟**：
    它让人去查一条根本没断的链路。
    """
    return set(
        re.findall(rf"{prefix}::([A-Z][A-Za-z0-9_]*)\s*(?:=>|\||\(|\{{)", body)
    )


def report(label: str, all_v: list[str], done: set[str], has_fallback: bool) -> None:
    missing = [v for v in all_v if v not in done]
    print(f"\n=== {label}：{len(all_v)} 个变体，处理 {len(all_v) - len(missing)} ===")
    if has_fallback:
        print("（match 里有兜底 arm —— 下面这些**不会报错，会静默走兜底**）")
    else:
        print("（无兜底，漏掉的会编译报错）")
    for v in missing:
        print("  未处理:", v)


def main() -> None:
    acts = variants_of(ACTION, "UiAction")
    a_body = body_of(CORE, "fn apply_one")
    a_done = handled(a_body, "A")
    has_catch = bool(re.search(r"^\s*_ *=>", a_body, re.M))
    report("UiAction → apply_one", acts, a_done, has_catch)

    cmds = variants_of(CORE, "AppCmd")
    # 外壳那段是从 `match c {` 开始的（首 arm 是 AppCmd::Redraw）
    m_body = body_of(MAIN, "match c {")
    m_done = handled(m_body, "AppCmd")
    has_catch_m = bool(re.search(r"^\s*_ *=>", m_body, re.M))
    report("AppCmd → 外壳", cmds, m_done, has_catch_m)


if __name__ == "__main__":
    main()
