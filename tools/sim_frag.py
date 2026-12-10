"""用 Python 复现 frag 的重组算法，找出「在拼帧数只有 2」的原因。

`push` 是纯算法（没有系统调用、没有时间依赖），所以可以照着 Rust 源码逐行翻译。
这样在**没有 Rust 工具链**的情况下也能独立验证。

对应源码（crates/cast/src/frag.rs）：
  FRAG_HDR_LEN = 17, MAX_PAYLOAD = 1200
  MAX_FRAME_BYTES = 32*1024*1024
  MAX_PENDING_FRAMES = 64
  decode: frame_id=b[0..4] ts=b[4..8] flags=b[8] idx=b[9..11] total=b[11..13] len=b[13..17]
  push:
    1) length < 17 -> reject(bad)
    2) body.len() != payload_len -> reject(bad)
    3) total == 0 or idx >= total -> reject(bad)
    4) total*MAX_PAYLOAD > max_frame_bytes+MAX_PAYLOAD -> reject(bad)
    5) 上限: 新 id 且 len >= MAX_PENDING_FRAMES -> reject(bad)
    6) entry(id).or_insert_with(Slot{total, have:0, parts:[None]*total})
    7) slot.total != total -> remove + reject(bad)
    8) have += 1 if parts[idx] is None
    9) have == total -> remove + return frame
"""
FRAG_HDR_LEN = 17
MAX_PAYLOAD = 1200
MAX_FRAME_BYTES = 32 * 1024 * 1024
MAX_PENDING_FRAMES = 64


def make_pkt(frame_id, idx, total, payload_len):
    b = bytearray()
    b += frame_id.to_bytes(4, "big")
    b += (100).to_bytes(4, "big")
    b.append(0)
    b += idx.to_bytes(2, "big")
    b += total.to_bytes(2, "big")
    b += payload_len.to_bytes(4, "big")
    b += bytes(payload_len)
    return bytes(b)


class Reassembler:
    def __init__(self, max_frame_bytes):
        self.slots = {}
        self.max_frame_bytes = max_frame_bytes
        self.bad = 0

    def pending(self):
        return len(self.slots)

    def push(self, pkt):
        if len(pkt) < FRAG_HDR_LEN:
            self.bad += 1
            return None
        frame_id = int.from_bytes(pkt[0:4], "big")
        idx = int.from_bytes(pkt[9:11], "big")
        total = int.from_bytes(pkt[11:13], "big")
        payload_len = int.from_bytes(pkt[13:17], "big")
        body = pkt[FRAG_HDR_LEN:]
        if len(body) != payload_len:
            self.bad += 1
            return None
        if total == 0 or idx >= total:
            self.bad += 1
            return None
        if total * MAX_PAYLOAD > self.max_frame_bytes + MAX_PAYLOAD:
            self.bad += 1
            return None
        if frame_id not in self.slots and len(self.slots) >= MAX_PENDING_FRAMES:
            self.bad += 1
            return None
        if frame_id not in self.slots:
            self.slots[frame_id] = {"total": total, "have": 0, "parts": [None] * total}
        slot = self.slots[frame_id]
        if slot["total"] != total:
            self.bad += 1
            del self.slots[frame_id]
            return None
        if slot["parts"][idx] is None:
            slot["parts"][idx] = body
            slot["have"] += 1
        if slot["have"] == slot["total"]:
            del self.slots[frame_id]
            return b"".join(p for p in slot["parts"] if p)
        return None


# ---- 复现测试
r = Reassembler(MAX_FRAME_BYTES)
rounds = MAX_PENDING_FRAMES + 50
for i in range(rounds):
    r.push(make_pkt(i, 0, 4, 32))

print(f"rounds={rounds}")
print(f"pending={r.pending()}  bad={r.bad}")
print()

if r.pending() == MAX_PENDING_FRAMES:
    print("=> 复现不出「2」：Python 版得到 64（与期望一致）")
    print("   说明 Rust 侧的行为与算法不符 —— 要么别处还动了 slots，要么常量/测试代码不同。")
else:
    print(f"=> 复现了「{r.pending()}」")

# 顺带看看：如果每个 id 发两片会怎样
r2 = Reassembler(MAX_FRAME_BYTES)
for i in range(rounds):
    r2.push(make_pkt(i, 0, 4, 32))
    r2.push(make_pkt(i, 1, 4, 32))
print(f"\n（对照）每个 id 发两片：pending={r2.pending()} bad={r2.bad}")
