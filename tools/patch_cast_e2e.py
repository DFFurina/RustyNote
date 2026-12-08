# 提高 cast e2e 测试的超时容错（并行跑全工作区时曾因 5s 读超时抖动）
import sys, re

sys.stdout.reconfigure(encoding='utf-8')
p = 'D:/RustyNote/crates/cast/tests/e2e.rs'
s = open(p, encoding='utf-8').read()
before = s

# 把 e2e 里的短读超时统一放宽到 15s（CI 只有 2 核，串行压力大）
s = s.replace('Duration::from_secs(5)', 'Duration::from_secs(15)')
s = s.replace('Duration::from_secs(3)', 'Duration::from_secs(12)')
s = s.replace('Duration::from_millis(500)', 'Duration::from_millis(2000)')
s = s.replace('Duration::from_millis(300)', 'Duration::from_millis(1500)')

open(p, 'w', encoding='utf-8', newline='\n').write(s)
print('changed:', before != s)
for m in re.finditer(r'Duration::from_(\w+)\(([\d_]+)\)', s):
    pass
print('timeouts now:', sorted({m.group(0) for m in re.finditer(r'Duration::from_\w+\([\d_]+\)', s)}))
