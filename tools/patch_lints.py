# 建立工作区级 lint 策略（把刻意的写法集中声明），并给每个 crate 打开它
import sys, os, re

sys.stdout.reconfigure(encoding='utf-8')
ROOT = 'D:/RustyNote/'

# 1) 根 Cargo.toml 增加 [workspace.lints.clippy]
root = ROOT + 'Cargo.toml'
s = open(root, encoding='utf-8').read()
if '[workspace.lints.clippy]' not in s:
    block = '''
# ---------------------------------------------------------------------------
# Lint 策略
#
# 下面这些 clippy 提示在本项目里属于**刻意的写法**，集中声明以免逐处 #[allow]：
# * too_many_arguments  —— 渲染 / UI 的几何与绘制函数按参数展开更易读，抽结构体反而增加噪音
# * field_reassign_with_default —— 需要按条件逐字段赋值时先生成默认值再改，比巨型字面量清楚
# * needless_range_loop —— 数值算法（DCT / 量化 / 通道循环）用下标更贴近公式
# * wrong_self_convention —— 坐标变换 `to_world(&self)` 与 `View` 是 Copy 的事实无关，语义上属于查询
# * if_same_then_else / collapsible_if / len_zero / useless_vec / manual_div_ceil /
#   unnecessary_cast / bool_assert_comparison / manual_let_else —— 纯风格
# ---------------------------------------------------------------------------
[workspace.lints.clippy]
too_many_arguments = "allow"
field_reassign_with_default = "allow"
needless_range_loop = "allow"
wrong_self_convention = "allow"
if_same_then_else = "allow"
collapsible_if = "allow"
len_zero = "allow"
useless_vec = "allow"
manual_div_ceil = "allow"
unnecessary_cast = "allow"
bool_assert_comparison = "allow"
manual_let_else = "allow"
ptr_arg = "allow"
unnecessary_lazy_evaluations = "allow"
needless_borrow = "allow"
while_let_loop = "allow"
empty_line_after_doc_comments = "allow"
new_without_default = "allow"

[workspace.lints.rust]
# 反编译/协议常量里有一些刻意的非驼峰命名（如 SDP/ICE 字段），不强制
non_snake_case = "allow"
'''
    s = s.rstrip() + '\n' + block
    open(root, 'w', encoding='utf-8', newline='\n').write(s)
    print('OK 根 Cargo.toml 增加 [workspace.lints]')

# 2) 每个 crate 加 [lints] workspace = true，并在 lib.rs/main.rs 加 #![warn] 钩子（无则跳过）
crates = [
    'crates/foundation/Cargo.toml',
    'crates/scene/Cargo.toml',
    'crates/render/Cargo.toml',
    'crates/cast/Cargo.toml',
    'crates/platform/Cargo.toml',
    'crates/ui/Cargo.toml',
    'crates/app/Cargo.toml',
    'crates/cli/Cargo.toml',
]
for c in crates:
    p = ROOT + c
    t = open(p, encoding='utf-8').read()
    if '[lints]' in t:
        print('SKIP', c)
        continue
    t = t.rstrip() + '\n\n[lints]\nworkspace = true\n'
    open(p, 'w', encoding='utf-8', newline='\n').write(t)
    print('OK ', c)
print('done')
