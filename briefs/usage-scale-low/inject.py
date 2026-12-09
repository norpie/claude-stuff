import sys; sys.path.insert(0,'/tmp/usage-scale')
from lib import *
from mech import rounds
from proto import est
def local(a,s,k=.1,T_=1.5):
    """level rises by the excess gained since the reference when it beats T_ + k*scaled local usage"""
    out=np.zeros(len(a));key=None
    for i,p in enumerate(a):
        if (p[1],p[3])!=key:
            key=(p[1],p[3]); base=0;ref=(0,0) if p[6]<=1e9 else None;open_=False;e=0;peak=0
        if not p[7]:
            x=p[4]-s*p[6]; y=x-k*s*p[6]
            if open_:
                if x>peak: peak=x;py=y; e=base+peak-ref[0]
                elif y<py-T_: open_=False; ref=(x,y)
            else:
                if y<=ref[1]: ref=(x,y)
                elif y-ref[1]>T_: open_=True;base=e;peak=x;py=y;e=base+x-ref[0]
        e=max(e,p[5]); out[i]=e
    return out
def inject(a,since,h0,h1,rate,idle=False):
    b=a.copy(); w=b[:,3]==since
    t=(b[:,0]-since)/3600
    add=rate*np.clip(t-h0,0,h1-h0)
    b[w,4]=np.floor(b[w,4]+add[w]+1e-9); return b,rate*(h1-h0)
a=load('/tmp/usage-scale/p-0.csv'); E=sorted(set(a[:,3])); A,B=E[1],E[2]
endof=lambda e,a,s:e[np.flatnonzero(a[:,3]==s)[-1]]
# idle spells in B
x=a[a[:,3]==B]; h=(x[:,0]-B)/3600
H=np.arange(0,168); use=np.interp(H+1,h,x[:,6])-np.interp(H,h,x[:,6]); print('B local % per hour'); print(np.round(use*.0257,1).reshape(7,24))
cases=[('none',None),('B 10 pts over 10 h from 30',(B,30,40,1)),('B 1%/h 24 h from 100',(B,100,124,1)),('B .5%/h 48 h from 60',(B,60,108,.5)),('B 4%/h 5 h from 140',(B,140,145,4)),('B 4 pts over 8 h from 72',(B,72,80,.5)),('B .15%/h whole week',(B,0,168,.15)),('A 1%/h 12 h from 30',(A,30,42,1)),('A 10%/h 3h from 60',(A,60,63,10))]
for n,c in cases:
    b,tot=(a,0) if c is None else inject(a,*c); win=B if c is None else c[0]
    o=rounds(b,False); s=est(b)[1]
    r=[endof(env(b,o)[1],b,win),endof(env(b,s)[1],b,win)]
    v=['k%.2f T%.1f: %.1f'%(k,t,endof(local(b,s,k,t),b,win)) for k,t in((.05,1.5),(.1,1.5),(.1,2),(.2,1.5),(.2,2))]
    print('%-28s true %4.1f | old %.4f %.1f | block scale %.4f env %.1f | local %s'%(n,tot,o,r[0],s,r[1],' '.join(v)))
    if c is None: print('   A end: old %.1f env %.1f local %s'%(endof(env(b,o)[1],b,A),endof(env(b,s)[1],b,A),[round(endof(local(b,s,k,t),b,A),1) for k,t in((.05,1.5),(.1,1.5),(.1,2),(.2,1.5),(.2,2))]))
