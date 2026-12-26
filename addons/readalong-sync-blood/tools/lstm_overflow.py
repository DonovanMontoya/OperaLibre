# python3 -I lstm_overflow.py DECODER.onnx TAP   does the reference's LSTM clip its sums? Recomputes the output gate both
# ways, exactly and with pairs clipped to 16 bits, for the places where the reference and an exact sum disagree.
import sys,struct,math,array
D=open(sys.argv[1],'rb').read();n=640
W=array.array('b',D[678014:2316414]);R=array.array('b',D[2316457:3954857]);B=array.array('f',D[1218:21698]);E=D[21835:677835]
sw,sr,se=0.004702844191342592,0.019794777035713196,0.0367855429649353
b=open(sys.argv[2],'rb').read();i=0;runs={}
while i<len(b):
    r,out,k=struct.unpack_from('<3I',b,i);i+=12;name=b[i:i+k].decode();i+=k;et,nd=struct.unpack_from('<2I',b,i);i+=8;d=struct.unpack_from('<%dq'%nd,b,i);i+=8*nd
    c=math.prod(d);w={1:4,6:4,7:8}.get(et,1)
    if name in('targets','states.1','outputs','74') and c<=640:runs.setdefault(r,{})[name]=array.array('i' if et==6 else 'f',b[i:i+c*4])
    i+=c*w
def quant(v):
    lo,hi=min(0,min(v)),max(0,max(v));s=(hi-lo)/255 or 1;z=round(-lo/s);return s,z,[max(0,min(255,round(x/s)+z)) for x in v]
def dot(q,M,j,clip):
    t=0
    for k in range(0,n,2):
        p=q[k]*M[k*2560+j]+q[k+1]*M[(k+1)*2560+j];t+=max(-32768,min(32767,p)) if clip else p
    return t
sig=lambda x:1/(1+math.exp(-x));T=[0,0,0,0]
for r,v in sorted(runs.items()):
    if 'targets' not in v:continue
    x=[(E[v['targets'][0]*n+k]-126)*se for k in range(n)];a,za,qa=quant(x);h,zh,qh=quant(v['states.1'])
    for j in range(n):
        g=n+j;o=[]
        # places where any pair could clip at all
        for clip in(0,1):
            sx=dot(qa,W,g,clip)-za*sum(W[k*2560+g] for k in range(n));sh=dot(qh,R,g,clip)-zh*sum(R[k*2560+g] for k in range(n))
            o.append(sig(B[g]+B[2560+g]+sx*a*sw+sh*h*sr)*math.tanh(v['74'][j]))
        if abs(o[0]-o[1])>1e-5:
            y=v['outputs'][j];T[0]+=1;T[1]+=abs(o[0]-y)<2e-6;T[2]+=abs(o[1]-y)<2e-6
            print('run %d place %d reference %.7f exact %.7f clipped %.7f'%(r,j,y,*o))
    if r>90:break
print('places where clipping matters %d; reference equals the exact sum in %d, the clipped sum in %d'%tuple(T[:3]))
