"""读三个 .db 的表结构。

**它们是 SQLite，不是 LiteDB** —— 原判「需要 LiteDB 2.x Shell，安装包里没有客户端工具」
两层都错：工具用错了，而 SQLite 用 Python 标准库的 `sqlite3` 就能读，不需要装任何东西。

**只读打开**（`mode=ro` URI），不改动安装包内容。
"""
import pathlib
import sqlite3

DBS = sorted(pathlib.Path("extracted").rglob("*.db"))

for p in DBS:
    print(f"=== {p.name}  ({p.stat().st_size} 字节) ===")
    try:
        con = sqlite3.connect(f"file:{p.as_posix()}?mode=ro", uri=True)
    except sqlite3.Error as e:
        print("  打开失败:", e)
        continue
    try:
        tables = con.execute(
            "SELECT name, sql FROM sqlite_master WHERE type='table' ORDER BY name"
        ).fetchall()
        if not tables:
            print("  （没有表）")
        for name, sql in tables:
            n = con.execute(f'SELECT COUNT(*) FROM "{name}"').fetchone()[0]
            print(f"  表 {name}  ({n} 行)")
            cols = con.execute(f'PRAGMA table_info("{name}")').fetchall()
            for cid, cname, ctype, notnull, dflt, pk in cols:
                flags = []
                if pk:
                    flags.append("PK")
                if notnull:
                    flags.append("NOT NULL")
                if dflt is not None:
                    flags.append(f"DEFAULT {dflt}")
                print(f"      {cname:24s} {ctype or '(无类型)':12s} {' '.join(flags)}")
        # 索引也一并列出（表结构的一部分）
        idx = con.execute(
            "SELECT name, tbl_name FROM sqlite_master WHERE type='index' AND sql IS NOT NULL"
        ).fetchall()
        for name, tbl in idx:
            print(f"  索引 {name} on {tbl}")
    finally:
        con.close()
    print()
