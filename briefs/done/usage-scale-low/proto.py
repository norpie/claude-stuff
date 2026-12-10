import sys; sys.path.insert(0,'/tmp/usage-scale')
from lib import *
from mech import rounds
def blocks(a,pct=5.0):
    b=a[(a[:,7]==0)]
    s0=(b[:,4]*b[:,6]).sum()/(b[:,6]**2).sum(); U=pct/s0
    out=[];key=None
    for p in b:
        k=(p[1],p[2],p[3])
        if k!=key:
            new=key is None or key[0]!=p[1] or key[2]!=p[3]
            key=k; p0,u0=(0,0) if new else (p[4],p[6])
            if not new: continue
        if p[6]-u0>=U: out.append((p[4]-p0,p[6]-u0)); p0,u0=p[4],p[6]
    return np.array(out).reshape(-1,2),U
def lad(bl,U):
    r=bl[:,0]/bl[:,1]; w=np.minimum(bl[:,1],U); o=np.argsort(r); c=np.cumsum(w[o]); return r[o][np.searchsorted(c,c[-1]/2)]
def trim(bl,s,U,c):
    k=abs(bl[:,0]-s*bl[:,1])<=c*np.maximum(1,bl[:,1]/U)
    w=np.minimum(1,U/bl[:,1])
    return (w*bl[:,0])[k].sum()/(w*bl[:,1])[k].sum(),k.mean()
def est(a,pct=5,c=1.5):
    bl,U=blocks(a,pct)
    if not len(bl): return np.nan,np.nan,0
    s=lad(bl,U); return s,trim(bl,s,U,c)[0],len(bl)
if __name__=='__main__':
    for f in('p-0.csv','p-2.csv'):
        a=load('/tmp/usage-scale/'+f); E=sorted(set(a[:,3]))
        print(f)
        sel={'all':a,'A':a[a[:,3]==E[-2]],'B':a[a[:,3]==E[-1]]}
        for n,x in sel.items():
            for pct in(3,5,8):
                l,t,k=est(x,pct,1.5); print('  %-4s block %d%%: median %.4f trimmed %.4f n %d | end else at trimmed %.1f'%(n,pct,l,t,k,env(x,t)[1][-1]))
        bl,U=blocks(a); s=lad(bl,U); print('  block residuals',np.round(bl[:,0]-s*bl[:,1],1))
        for e in E[-2:]:
            x=a[a[:,3]==e]; row=[]
            for t in np.arange(x[0,0]+21600,x[-1,0]+21600,21600*2):
                y=a[a[:,0]<=t]
                o=rounds(y,False)
                l,n,k=est(y); row.append('%s %.4f/%.1f -> %.4f/%.1f'%(T(t),o,env(y,o)[1][-1],n,env(y,n)[1][-1]))
            print('  since',T(e)); print('\n'.join('    '+r for r in row))
