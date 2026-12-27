# usage: python3 -I onnx_dump.py MODEL.onnx [--weights]   lists a model's nodes, inputs, outputs and weights
import sys, mmap, struct, collections
f=open(sys.argv[1],'rb'); B=mmap.mmap(f.fileno(),0,access=mmap.ACCESS_READ)
def var(p):
    r=s=0
    while 1:
        b=B[p]; p+=1; r|=(b&127)<<s; s+=7
        if b<128: return r,p
def fields(a,b):
    while a<b:
        k,a=var(a); w=k&7; n=k>>3
        if w==0: v,a=var(a); yield n,v
        elif w==2:
            l,a=var(a); yield n,(a,a+l); a+=l
        elif w==5: yield n,B[a:a+4]; a+=4
        elif w==1: yield n,B[a:a+8]; a+=8
S=lambda r:B[r[0]:r[1]].decode()
sg=lambda v: v-(1<<64) if v>>63 else v
DT={1:'f32',2:'u8',3:'i8',6:'i32',7:'i64',9:'bool',10:'f16',11:'f64'}
def packed(r):
    a=r[0]; o=[]
    while a<r[1]: v,a=var(a); o.append(sg(v))
    return o
def tensor(r):
    dims=[];dt=0;name='';raw=None;fl=[];ints=[]
    for n,v in fields(*r):
        if n==1: dims+= packed(v) if isinstance(v,tuple) else [v]
        elif n==2: dt=v
        elif n==8: name=S(v)
        elif n==9: raw=v
        elif n==4: fl+= list(struct.unpack('<%df'%((v[1]-v[0])//4),B[v[0]:v[1]])) if isinstance(v,tuple) else [struct.unpack('<f',v)[0]]
        elif n in(5,7): ints+= packed(v) if isinstance(v,tuple) else [sg(v)]
    vals=None
    N=1
    for d in dims:N*=d
    if N<=16:
        if raw: 
            c={1:'f',2:'B',3:'b',6:'i',7:'q',9:'?',11:'d',10:'e'}[dt]; vals=struct.unpack('<%d%s'%(N,c),B[raw[0]:raw[1]])
        else: vals=tuple(fl or ints)
    return name,DT.get(dt,dt),dims,vals,raw,('raw' if raw else 'typed')
def attr(r):
    name='';val=None;t=None;fl=[];ints=[]
    for n,v in fields(*r):
        if n==1:name=S(v)
        elif n==2:val=struct.unpack('<f',v)[0]
        elif n==3:val=sg(v)
        elif n==4:val=S(v)
        elif n==5:val=('T',)+tensor(v)[1:4]
        elif n==6:val=('GRAPH',v)
        elif n==7:fl+= list(struct.unpack('<%df'%((v[1]-v[0])//4),B[v[0]:v[1]])) if isinstance(v,tuple) else [struct.unpack('<f',v)[0]]
        elif n==8:ints+= packed(v) if isinstance(v,tuple) else [sg(v)]
        elif n==20:t=v
    if t==6:val=fl
    if t==7:val=ints
    return name,val
def vinfo(r):
    name='';sh=[];et=0
    for n,v in fields(*r):
        if n==1:name=S(v)
        elif n==2:
            for a,b in fields(*v):
                if a==1:
                    for c,d in fields(*b):
                        if c==1:et=d
                        elif c==2:
                            for e,g in fields(*d):
                                q='?'
                                for h,i in fields(*g): q=i if h==1 else S(i)
                                sh.append(q)
    return name,DT.get(et,et),sh
def graph(r,ind=''):
    ops=collections.Counter();out=[]
    for n,v in fields(*r):
        if n==1:
            i=[];o=[];op='';at={};dom='';nm=''
            for a,b in fields(*v):
                if a==1:i.append(S(b))
                elif a==2:o.append(S(b))
                elif a==3:nm=S(b)
                elif a==4:op=S(b)
                elif a==5:k,x=attr(b);at[k]=x
                elif a==7:dom=S(b)
            ops[dom+':'+op if dom else op]+=1
            out.append((op,i,o,at,nm))
        elif n==5 : 
            t=tensor(v)
            if W or (t[3] is not None and '--small' in sys.argv): print(ind,'W',t[0],t[1],t[2],t[3],t[5],t[4])
        elif n==11:print(ind,'IN',vinfo(v))
        elif n==12:print(ind,'OUT',vinfo(v))
    print(ind,ops)
    if '--nodes' in sys.argv:
      for op,i,o,at,nm in out:
        print(ind,op,i,'->',o,{k:x for k,x in at.items() if not(isinstance(x,tuple) and x[0]=='GRAPH')})
        for k,x in at.items():
            if isinstance(x,tuple) and x[0]=='GRAPH': print(ind,' >>',k); graph(x[1],ind+'    ')
W='--weights' in sys.argv
for n,v in fields(0,len(B)):
    if n==7:graph(v)
    elif n==8:
        d='';ver=0
        for a,b in fields(*v):
            if a==1:d=S(b)
            else:ver=b
        print('opset',d,ver)
    elif n==14:
        print('META',[S(b) for a,b in fields(*v)])
    elif n in(1,2,3): print('field',n,v if n==1 else S(v))
