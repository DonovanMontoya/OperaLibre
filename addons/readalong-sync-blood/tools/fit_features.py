# python3 -I fit_features.py SOUND.wav TAP   finds which feature settings give the reference's own encoder input
import sys,struct,math,cmath
w=open(sys.argv[1],'rb').read(); i=12
while w[i:i+4]!=b'data': i+=8+struct.unpack('<I',w[i+4:i+8])[0]
n=struct.unpack('<I',w[i+4:i+8])[0]//2; x=[s/32768 for s in struct.unpack('<%dh'%n,w[i+8:i+8+2*n])]
t=open(sys.argv[2],'rb'); run,isout,ln=struct.unpack('<3I',t.read(12)); name=t.read(ln); et,nd=struct.unpack('<2I',t.read(8)); d=struct.unpack('<%dq'%nd,t.read(8*nd))
B,T=d[1],d[2]; ref=struct.unpack('<%df'%(B*T),t.read(4*B*T)); print(name,d,'samples',n)
mel=lambda h:h*3/200 if h<1000 else 15+math.log(h/1000)*27/math.log(6.4)
hz=lambda m:m*200/3 if m<15 else 1000*math.exp((m-15)*math.log(6.4)/27)
def bank(lo,hi):
    e=[hz(mel(lo)+(mel(hi)-mel(lo))*k/(B+1)) for k in range(B+2)]; o=[]
    for b in range(B):
        a,c,z=e[b:b+3]; o.append([(k,min((k*31.25-a)/(c-a),(z-k*31.25)/(z-c))*2/(z-a)) for k in range(257) if a<k*31.25<z])
    return o
win={'hann':[.5-.5*math.cos(2*math.pi*k/399) for k in range(400)],'hann-periodic':[.5-.5*math.cos(2*math.pi*k/400) for k in range(400)],'hamming':[.54-.46*math.cos(2*math.pi*k/399) for k in range(400)]}
win['povey']=[v**.85 for v in win['hann']]
def fft(a):
    if len(a)==1:return a
    e=fft(a[::2]);o=fft(a[1::2]);h=len(a)//2;q=[cmath.exp(-2j*math.pi*k/len(a))*o[k] for k in range(h)]
    return [e[k]+q[k] for k in range(h)]+[e[k]-q[k] for k in range(h)]
def refl(i):
    while i<0 or i>=n:i=-i-1 if i<0 else 2*n-1-i
    return x[i]
for wn,W in win.items():
  for pre in (.97,0):
    for dc in (0,1):
      P=[]
      for f in range(T):
        s=f*160+80-200;v=[refl(s+k) for k in range(400)]
        if dc:m=sum(v)/400;v=[u-m for u in v]
        v=[(v[k]-pre*v[max(k-1,0)])*W[k] for k in range(400)]
        P.append([abs(c)**2 for c in fft(v+[0]*112)[:257]])
      for lo,hi in ((0,8000),(0,7600),(20,7600)):
        M=bank(lo,hi);err=mx=0
        for b in range(B):
          r=[math.log(sum(p[k]*g for k,g in M[b])+2**-24) for p in P];m=sum(r)/T;sd=math.sqrt(sum((u-m)**2 for u in r)/T)+1e-5
          for f in range(T):e=abs((r[f]-m)/sd-ref[b*T+f]);err+=e;mx=max(mx,e)
        print('%-14s pre %.2f dc %d %5d-%d mean gap %.5f most %.4f'%(wn,pre,dc,lo,hi,err/B/T,mx))
