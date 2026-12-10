"""对比各派发点：枚举变体数 vs 实际写了 arm 的数量。

上一版证明了 `UiAction`(84) 与 `AppCmd`(21) 没有死键。这里把同一套检查
扩展到投屏这条链上的三个派发点：

  CastEvent   （cast → 桥接）  消费在 cast_bridge.rs 的 `poll()`
  BridgeEvent （桥接 → core）  消费在 core.rs 的 `poll_cast()`
  InputEvent  （外壳 → core）  消费在 core.rs 的 `handle_input()`

**有兜底 arm 的才危险**：漏一个不报错，只是静默失联。无兜底的漏一个就编译不过。
"""
import pathlib
import re

BRIDGE = pathlib.Path("crates/app/src/cast_bridge.rs")
CORE = pathlib.Path("crates/app/src/core.rs")
EVENT = pathlib.Path("crates/cast/src/event.rs")
INPUT = pathlib.Path("crates/app/src/input.rs")


def variants(path: pathlib.Path, name: str) -> list[str]:
    text = path.read_text(encoding="utf-8")
    m = re.search(rf"pub enum {name}\s*\{{(.*?)\n\}}", text, re.S)
    if not m:
        raise SystemExit(f"找不到 enum {name} in {path}")
    return sorted(set(re.findall(r"^\s{4}([A-Z][A-Za-z0-9_]*)\s*(?:[,(]|\{|\s*$)", m.group(1), re.M)))


def body(path: pathlib.Path, sig: str) -> str:
    text = path.read_text(encoding="utf-8")
    i = text.find(sig)
    if i < 0:
        raise SystemExit(f"找不到 {sig} in {path}")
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


def arms(text: str, prefix: str) -> set[str]:
    # 三种 arm 形态都认，尤其别漏 `X { 字段 } =>`（上一版在这里误报过）
    return set(re.findall(rf"{prefix}::([A-Z][A-Za-z0-9_]*)\s*(?:=>|\||\(|\{{)", text))


def check(label, all_v, body_text, prefix) -> int:
    done = arms(body_text, prefix)
    missing = [v for v in all_v if v not in done]
    catch = bool(re.search(r"^\s*_ *=>", body_text, re.M))
    verdict = "有兜底，漏掉会**静默失联**" if catch else "无兜底，漏掉会编译报错"
    print(f"{label:32s} {len(all_v):>3d} 个变体 / 写了 {len(all_v) - len(missing):>3d}，{verdict}")
    for v in missing:
        print("      未处理:", v)
    return len(missing)


def main() -> None:
    n = 0
    n += check("CastEvent → 桥接", variants(EVENT, "CastEvent"), body(BRIDGE, "pub fn poll(&mut self)"), "CastEvent")
    n += check(
        "BridgeEvent → core",
        variants(BRIDGE, "BridgeEvent"),
        body(CORE, "pub fn poll_cast(&mut self)"),
        "BridgeEvent",
    )
    n += check(
        "InputEvent → core",
        variants(INPUT, "InputEvent"),
        body(CORE, "pub fn handle_input(&mut self, ev: InputEvent)"),
        "InputEvent",
    )
    print()
    print("合计未处理:", n)


if __name__ == "__main__":
    main()
