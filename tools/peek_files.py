# 直接打印若干关键文件的 UTF-8 内容，判断是否真的乱码（避免把控制台渲染问题当成文件问题）
import sys

sys.stdout.reconfigure(encoding='utf-8')

for p in ['.gitignore', '.gitattributes', 'crates/scene/Cargo.toml', 'README.md', 'CONTRIBUTING.md']:
    print('=' * 70)
    print('FILE:', p)
    raw = open('D:/RustyNote/' + p, 'rb').read()
    print('bom =', raw[:3] == b'\xef\xbb\xbf', '| bytes =', len(raw))
    try:
        s = raw.decode('utf-8')
    except UnicodeDecodeError as e:
        print('NOT UTF-8:', e)
        continue
    for i, line in enumerate(s.splitlines()[:14], 1):
        print(f'{i:3d}| {line}')
    # 丢字节痕迹
    import re
    lost = re.findall(r'[\u4e00-\u9fff]\?(?=\S)', s)
    print('CJK 后紧跟 ? 的次数 =', len(lost), lost[:5])
