#!/usr/bin/env python3
"""unrounded.py ENCODER.int8.onnx OUT.onnx   the same graph with the same 8-bit weights, but nothing else rounded to 8 bits: what the encoder
on a graphics card has to answer. Every DynamicQuantizeLinear goes, and MatMulInteger and ConvInteger become MatMul and Conv. The weights are written
out as floats, four times as large: given 8-bit ones, ONNX Runtime 1.28 rounds what it multiplies them with after all."""
import struct, sys
B = open(sys.argv[1], 'rb').read()
def var(p):
    r = s = 0
    while 1:
        b = B[p]; p += 1; r |= (b & 127) << s; s += 7
        if b < 128: return r, p
def fields(a, b):
    """Every field as number, value or range, and where it begins and ends."""
    while a < b:
        at = a; k, a = var(a)
        if k & 7 == 0: v, a = var(a)
        elif k & 7 == 2: n, a = var(a); v = (a, a + n); a += n
        else: n = 4 if k & 7 == 5 else 8; v = B[a:a + n]; a += n
        yield k >> 3, v, at, a
def v(n):
    o = b''
    while n > 127: o += bytes([n & 127 | 128]); n >>= 7
    return o + bytes([n])
f = lambda n, b: v(n << 3 | 2) + v(len(b)) + b
def node(op, ins, outs, attrs=b''): return f(1, b''.join(f(1, x.encode()) for x in ins) + b''.join(f(2, x.encode()) for x in outs) + f(4, op.encode()) + attrs)
def tensor(r):
    """Name, dimensions, kind, bytes, and the one float or whole number of a small tensor."""
    name, dims, kind, raw, one = '', [], 0, b'', None
    for n, x, a, b in fields(*r):
        if n == 1:
            if isinstance(x, tuple):
                p = x[0]
                while p < x[1]: d, p = var(p); dims.append(d)
            else: dims.append(x)
        if n == 2: kind = x
        if n == 8: name = B[x[0]:x[1]].decode()
        if n == 9: raw = B[x[0]:x[1]]
        if n == 4: one = struct.unpack('<f', B[x[0]:x[0] + 4] if isinstance(x, tuple) else x)[0]
        if n in (5, 7): one = var(x[0])[0] if isinstance(x, tuple) else x
    return name, dims, kind, raw, one
def as_floats(name, w, scale, zero):
    signed = w[2] == 3; table = [struct.pack('<f', ((b - 256 if signed and b > 127 else b) - (zero[4] or 0)) * scale[4]) for b in range(256)]
    return f(5, b''.join(v(1 << 3) + v(d) for d in w[1]) + v(2 << 3) + v(1) + f(8, name.encode()) + f(9, b''.join(map(table.__getitem__, w[3]))))
out, graph = [], []; source = {}; count = {}
for n, r, a, b in fields(0, len(B)):
    if n != 7: out.append(B[a:b]); continue
    parts = list(fields(*r)); nodes = {}; known = {}
    for n, r, a, b in parts:
        if n == 5: t = tensor(r); known[t[0]] = t
    for n, r, a, b in parts:
        if n != 1: continue
        i, o, op, at = [], [], '', b''
        for n2, r2, a2, b2 in fields(*r):
            if n2 == 1: i.append(B[r2[0]:r2[1]].decode())
            if n2 == 2: o.append(B[r2[0]:r2[1]].decode())
            if n2 == 4: op = B[r2[0]:r2[1]].decode()
            if n2 == 5: at += B[a2:b2]
        nodes[a] = i, o, op, at
        if op == 'DynamicQuantizeLinear': source[o[0]] = i[0]; count[o[1]] = 1
    for n, r, a, b in parts:
        if n == 5 and tensor(r)[0].endswith('_quantized'): continue
        if n != 1: graph.append(B[a:b]); continue
        i, o, op, at = nodes[a]
        if op == 'DynamicQuantizeLinear': continue
        if op in ('MatMulInteger', 'ConvInteger'):
            graph.append(as_floats(o[0] + '_weights', known[i[1]], known[i[1][:-len('_quantized')] + '_scale'], known[i[3]]))
            graph.append(node(op[:-7], [source[i[0]], o[0] + '_weights'], [o[0]], at))
        elif op == 'Mul' and i[0] in count: graph.append(node('Constant', [], o, f(5, f(1, b'value') + f(5, v(1 << 3 | 0) + v(1) + v(2 << 3 | 0) + v(1) + f(9, struct.pack('<f', 1))) + v(20 << 3) + v(4))))
        else: graph.append(B[a:b])
    out.append(f(7, b''.join(graph)))
open(sys.argv[2], 'wb').write(b''.join(out)); print(len(source), 'roundings taken out')
