"""Makes the PTX for an exact product of 16-bit rows and 8-bit weights. Tiles of 64 rows by 64 columns, 256 threads a tile."""
def ptx(un=8):
    o=[]; e=o.append
    e('''.version 6.0
.target sm_60
.address_size 64
.visible .entry product(.param .u64 A, .param .u64 W, .param .u64 O, .param .u32 K, .param .u32 cols, .param .s32 zero)
{
.shared .align 8 .b8 sa[8192];
.shared .align 8 .b8 sw[8192];
.reg .u64 %rd<64>; .reg .u32 %r<128>; .reg .s32 %s<128>; .reg .s16 %h<512>; .reg .pred %p<16>; .reg .b64 %d<64>; .reg .u16 %u<64>;
ld.param.u64 %rd1,[A]; ld.param.u64 %rd2,[W]; ld.param.u64 %rd3,[O]; ld.param.u32 %r1,[K]; ld.param.u32 %r2,[cols]; ld.param.s32 %s100,[zero];
cvta.to.global.u64 %rd1,%rd1; cvta.to.global.u64 %rd2,%rd2; cvta.to.global.u64 %rd3,%rd3;
mov.u32 %r3,%tid.x; and.b32 %r4,%r3,15; shr.u32 %r5,%r3,4;
mov.u32 %r6,%ctaid.x; mov.u32 %r7,%ctaid.y;
cvt.s16.s32 %h500,%s100;
// global row panel (i) and column panel (j) of this thread
shl.b32 %r8,%r7,4; add.u32 %r8,%r8,%r5; shl.b32 %r9,%r6,4; add.u32 %r9,%r9,%r4;
''')
    for i in range(16): e(f'mov.s32 %s{i},0;')
    # loader: thread t loads panel t/16 (of 16), k offsets (t%16)+16*q for q 0..3
    e('''
// bases of the panels this thread loads: panel r5 of the rows, panel r5 of the columns, place r4 on
shl.b32 %r10,%r7,4; add.u32 %r10,%r10,%r5; mad.lo.u32 %r10,%r10,%r1,%r4; mul.wide.u32 %rd4,%r10,8; add.u64 %rd4,%rd4,%rd1;
shl.b32 %r11,%r6,4; add.u32 %r11,%r11,%r5; mad.lo.u32 %r11,%r11,%r1,%r4; mul.wide.u32 %rd5,%r11,4; add.u64 %rd5,%rd5,%rd2;
mov.u32 %r12,0;
mov.u32 %r20,sa; mov.u32 %r21,sw;
mad.lo.u32 %r22,%r5,512,%r20; shl.b32 %r23,%r4,3; add.u32 %r22,%r22,%r23;
mad.lo.u32 %r24,%r5,512,%r21; add.u32 %r24,%r24,%r23;
mad.lo.u32 %r25,%r5,512,%r20; mad.lo.u32 %r26,%r4,512,%r21;
CHUNK:
''')
    for q in range(4):
        e(f'ld.global.b64 %d1,[%rd4+{q*128}]; st.shared.b64 [%r22+{q*128}],%d1;')
        e(f'ld.global.u32 %r30,[%rd5+{q*64}];')
        for b in range(4): e(f'bfe.u32 %r{31+b},%r30,{8*b},8; cvt.u16.u32 %u{b},%r{31+b}; sub.s16 %h{501+b},%u{b},%h500;')
        e(f'mov.b64 %d2,{{%h501,%h502,%h503,%h504}}; st.shared.b64 [%r24+{q*128}],%d2;')
    e('add.u64 %rd4,%rd4,512; add.u64 %rd5,%rd5,256; bar.sync 0;')
    e('mov.u32 %r40,0; mov.u32 %r41,%r25; mov.u32 %r42,%r26;\nINNER:')
    for k in range(un):
        e(f'ld.shared.b64 %d3,[%r41+{k*8}]; ld.shared.b64 %d4,[%r42+{k*8}]; mov.b64 {{%h1,%h2,%h3,%h4}},%d3; mov.b64 {{%h5,%h6,%h7,%h8}},%d4;')
        for i in range(4):
            for j in range(4): e(f'mad.wide.s16 %s{i*4+j},%h{1+i},%h{5+j},%s{i*4+j};')
    e(f'''add.u32 %r41,%r41,{un*8}; add.u32 %r42,%r42,{un*8}; add.u32 %r40,%r40,{un}; setp.lt.u32 %p1,%r40,64; @%p1 bra INNER;
bar.sync 0; add.u32 %r12,%r12,64; setp.lt.u32 %p2,%r12,%r1; @%p2 bra CHUNK;
shl.b32 %r50,%r8,2; shl.b32 %r51,%r9,2;''')
    for i in range(4):
        e(f'add.u32 %r52,%r50,{i}; mad.lo.u32 %r52,%r52,%r2,%r51; mul.wide.u32 %rd10,%r52,4; add.u64 %rd10,%rd10,%rd3; st.global.v4.s32 [%rd10],{{%s{i*4},%s{i*4+1},%s{i*4+2},%s{i*4+3}}};')
    e('ret;\n}'); return '\n'.join(o)
if __name__=='__main__': print(ptx())
