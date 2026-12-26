"""The same product with floats: a row value and a weight are at most 255, so 256 products add up exactly in 24 bits.
Each thread keeps 8 by 8 sums. usage: gen2.py TR TC KC UNROLL"""
import sys
TR,TC,KC,UN=map(int,sys.argv[1:5]); N=(TR//8)*(TC//8); FL=256//KC
o=[]; e=o.append
e(f'''.version 6.0
.target sm_60
.address_size 64
.visible .entry product(.param .u64 A, .param .u64 W, .param .u64 O, .param .u32 K, .param .u32 cols, .param .s32 zero)
{{
.shared .align 16 .b8 sa[{TR*KC*4}];
.shared .align 16 .b8 sw[{TC*KC*4}];
.reg .u64 %rd<64>; .reg .u32 %r<128>; .reg .s32 %s<128>; .reg .s16 %h<64>; .reg .pred %p<16>; .reg .b64 %d<8>; .reg .f32 %f<256>;
ld.param.u64 %rd1,[A]; ld.param.u64 %rd2,[W]; ld.param.u64 %rd3,[O]; ld.param.u32 %r1,[K]; ld.param.u32 %r2,[cols]; ld.param.s32 %s100,[zero];
cvta.to.global.u64 %rd1,%rd1; cvta.to.global.u64 %rd2,%rd2; cvta.to.global.u64 %rd3,%rd3;
cvt.rn.f32.s32 %f200,%s100;
mov.u32 %r3,%tid.x; rem.u32 %r4,%r3,{TC//8}; div.u32 %r5,%r3,{TC//8};
mov.u32 %r6,%ctaid.x; mov.u32 %r7,%ctaid.y; mov.u32 %r20,sa; mov.u32 %r21,sw;
mov.u32 %r12,0; mov.u32 %r13,0;''')
for i in range(64): e(f'mov.s32 %s{i},0; mov.f32 %f{i},0f00000000;')
e('CHUNK:')
def load(tile,base,ctaid,sh,item,isw):
    P=tile//4; items=P*KC; per=items//N
    # item index x = tid + N*q : panel x / KC, place x % KC
    for q in range(per):
        e(f'add.u32 %r30,%r3,{N*q}; div.u32 %r31,%r30,{KC}; rem.u32 %r32,%r30,{KC}; mad.lo.u32 %r33,{ctaid},{P},%r31; mad.lo.u32 %r33,%r33,%r1,%r12; add.u32 %r33,%r33,%r32; mul.wide.u32 %rd4,%r33,{item}; add.u64 %rd4,%rd4,{base};')
        e(f'mad.lo.u32 %r34,%r31,{KC},%r32; shl.b32 %r34,%r34,4; add.u32 %r34,%r34,{sh};')
        if isw:
            e('ld.global.u32 %r35,[%rd4];')
            for b in range(4): e(f'bfe.u32 %r{36+b},%r35,{8*b},8; cvt.rn.f32.u32 %f{210+b},%r{36+b}; sub.f32 %f{210+b},%f{210+b},%f200;')
        else:
            e('ld.global.v4.s16 {%h1,%h2,%h3,%h4},[%rd4];')
            for b in range(4): e(f'cvt.rn.f32.s16 %f{210+b},%h{1+b};')
        e('st.shared.v4.f32 [%r34],{%f210,%f211,%f212,%f213};')
load(TR,'%rd1','%r7','%r20',8,False); load(TC,'%rd2','%r6','%r21',4,True)
e(f'bar.sync 0; mad.lo.u32 %r41,%r5,{2*KC*16},%r20; mad.lo.u32 %r42,%r4,{2*KC*16},%r21; mov.u32 %r40,0;\nINNER:')
for k in range(UN):
    e(f'ld.shared.v4.f32 {{%f100,%f101,%f102,%f103}},[%r41+{k*16}]; ld.shared.v4.f32 {{%f104,%f105,%f106,%f107}},[%r41+{k*16+KC*16}]; ld.shared.v4.f32 {{%f110,%f111,%f112,%f113}},[%r42+{k*16}]; ld.shared.v4.f32 {{%f114,%f115,%f116,%f117}},[%r42+{k*16+KC*16}];')
    for i in range(8):
        for j in range(8): e(f'fma.rn.f32 %f{i*8+j},%f{100+i},%f{110+j},%f{i*8+j};')
e(f'add.u32 %r41,%r41,{UN*16}; add.u32 %r42,%r42,{UN*16}; add.u32 %r40,%r40,{UN}; setp.lt.u32 %p1,%r40,{KC}; @%p1 bra INNER; bar.sync 0;')
e(f'add.u32 %r12,%r12,{KC}; add.u32 %r13,%r13,1; setp.lt.u32 %p2,%r12,%r1; setp.lt.u32 %p3,%r13,{FL}; and.pred %p4,%p2,%p3; @%p4 bra CHUNK; mov.u32 %r13,0;')
for i in range(64): e(f'cvt.rni.s32.f32 %s101,%f{i}; add.s32 %s{i},%s{i},%s101; mov.f32 %f{i},0f00000000;')
e(f'@%p2 bra CHUNK; mad.lo.u32 %r8,%r7,{TR//8},%r5; shl.b32 %r8,%r8,3; mad.lo.u32 %r9,%r6,{TC//8},%r4; shl.b32 %r9,%r9,3;')
for i in range(8):
    e(f'add.u32 %r52,%r8,{i}; mad.lo.u32 %r52,%r52,%r2,%r9; mul.wide.u32 %rd10,%r52,4; add.u64 %rd10,%rd10,%rd3;')
    for h in (0,4): e(f'st.global.v4.s32 [%rd10+{h*4}],{{%s{i*8+h},%s{i*8+h+1},%s{i*8+h+2},%s{i*8+h+3}}};')
e('ret;\n}'); print('\n'.join(o))
