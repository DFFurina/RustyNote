# 解析方法 IL：抽取 ldc.i4 常量、ldstr 字符串，用于还原 MessageID 枚举值与管道名
import struct, sys, json, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from asm_meta import parse, TABLES

OP_LDC_I4_M1 = 0x15
OP_LDC_I4_0 = 0x16
OP_LDC_I4_1 = 0x17
OP_LDC_I4_2 = 0x18
OP_LDC_I4_3 = 0x19
OP_LDC_I4_4 = 0x1A
OP_LDC_I4_5 = 0x1B
OP_LDC_I4_6 = 0x1C
OP_LDC_I4_7 = 0x1D
OP_LDC_I4_8 = 0x1E
OP_LDC_I4_S = 0x1F
OP_LDC_I4 = 0x20
OP_LDC_I8 = 0x21
OP_LDSTR = 0x72, ]
