# 全仓「丢字节 / 乱码」终检：
#   A) 非法 UTF-8
#   B) 汉字后紧跟半角 ? 再跟非空白（UTF-8 三字节被截断的典型痕迹）
#   C) 常见乱码组合（UTF-8 被按 GBK 解释）
# 覆盖所有会被提交的文件类型，包括无扩展名的隐藏文件。
import sys, os, re

sys.stdout.reconfigure(encoding='utf-8')

SKIP_DIRS = {'.git', 'target', 'target-ui', 'target-render', 'target-release', 'extracted',
             'decompiled', 'analysis', 'crack', 'out', 'bin', 'ilspy', 'dotnet', '__pycache__'}
TEXT_EXT = {'.rs', '.toml', '.md', '.yml', '.yaml', '.json', '.ps1', '.sh', '.py', '.txt', '.lock', '.html', '.js'}
NO_EXT_OK = {'.gitignore', '.gitattributes', '.editorconfig', 'LICENSE', 'Dockerfile', 'Makefile'}

SIGS = ['锛屻', '銆傜', '鐨勶紝', '涓€', '閫氳繃', '鏂囦欢', '鍐呭', '鏃犳硶', '鐢ㄦ埛', '鍙互',
        '杩欎釜', '涓嶆槸', '鎴戜滑', '鍦ㄨ', '鏈夌殑', '鍔熻兘', '鏄剧ず', '璁剧疆', '缂撳瓨', '鍥剧墖',
        '瀛楃', '璺緞', '鏃堕棿', '鍏充簬', '鐜板湪', '璇存槑', '鏈嶅姟', '鍒犻櫎', '瀹屾垚', '鏀寔',
        '鐢熸垚', '鍚庣', '涔嬪', '鐨勬', '浣跨敤', '鏋勫缓', '瀹夎', '鎻愪緵', '璁块棶', '鍔犺浇',
        '缁撴灉', '鎵€', '濡備綍', '鐩存帴', '鍏朵粬', '杈撳叆', '璁惧', '鍒涘缓', '缂栫爜', '鍦烘櫙',
        '妗ｆ', '鍏冪礌', '鐢诲竷', '鎶曞睆', '鏈嶅姟鍣', '榛樿', '缂栬瘧', '鏂囨。', '鍔犲瘑', '缂撳']

root = 'D:\\RustyNote'
SELF = os.path.abspath(__file__)
problems = []
checked = 0
for dirpath, dirnames, filenames in os.walk(root):
    dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS]
    for fn in filenames:
        ext = os.path.splitext(fn)[1].lower()
        if ext not in TEXT_EXT and fn not in NO_EXT_OK:
            continue
        p = os.path.join(dirpath, fn)
        if os.path.abspath(p) == SELF:
            continue  # 本文件含有特征词表，会自匹配
        try:
            raw = open(p, 'rb').read()
        except OSError:
            continue
        checked += 1
        rel = os.path.relpath(p, root)
        try:
            s = raw.decode('utf-8')
        except UnicodeDecodeError as e:
            problems.append((rel, 'not-utf8', str(e)))
            continue
        sig = [x for x in SIGS if x in s]
        lost = re.findall(r'[\u4e00-\u9fff]\?(?=\S)', s)
        if sig or lost:
            problems.append((rel, 'mojibake/lost-byte', f'组合 {sig[:4]} ?处 {len(lost)} 例 {lost[:3]}'))

print(f'checked {checked} text files')
if problems:
    print(f'PROBLEMS ({len(problems)}):')
    for rel, kind, info in problems:
        print(f'  [{kind}] {rel} -> {info}')
else:
    print('all clean: no encoding problems')
