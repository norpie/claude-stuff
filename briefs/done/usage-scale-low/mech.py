import sys; sys.path.insert(0,'/tmp/usage-scale')
from lib import *
def stretches(a,lv):
    out=[];last=None
    for p,l in zip(a,lv):
        if p[7]: continue
        if last and (last['end'],last['resets'],last['level'])==(p[1],p[2],l): last['m'].append((p[4],p[6],p[0]))
        else:
            fs=not(last and last['end']==p[1] and last['since']==p[3])
            last=dict(end=p[1],resets=p[2],since=p[3],level=l,fs=fs,m=[(p[4],p[6],p[0])]); out.append(last)
    return out
def parts(st):
    r={}
    for s in st:
        m=np.array(s['m']); y,u=m[:,0],m[:,1]
        if s['fs']: k=(T(s['end']),T(s['since']),'origin'); y=y-s['level']
        else:
            k=(T(s['end']),T(s['since']),'later'); y=y-y.mean();u=u-u.mean()
        a=r.setdefault(k,[0,0,0,0]); a[0]+=(y*u).sum();a[1]+=(u*u).sum();a[2]+=len(y);a[3]+=1
    return r
def rounds(a,show=True,n=50):
    b=a[a[:,7]==0]; s=(b[:,4]*b[:,6]).sum()/(b[:,6]**2).sum()
    for i in range(n):
        st=stretches(a,env(a,s)[0]); r=parts(st); tot=sum(v[1] for v in r.values())
        if show:
            print('round',i,'scale in %.5f end else %.1f'%(s,env(a,s)[1][-1]))
            for k,v in r.items(): print('   %-38s slope %.4f  weight %.2f  n %d in %d stretches'%(' '.join(k),v[0]/max(v[1],1e-9),v[1]/tot,v[2],v[3]))
        new=sum(v[0] for v in r.values())/tot
        done=abs(new-s)/s<1e-4; s=new
        if done: break
    return s
if __name__=='__main__':
    for f in('p-0.csv','p-2.csv'):
        a=load('/tmp/usage-scale/'+f); print('=====',f); s=rounds(a); print('final %.5f'%s)
        # moves inside later stretches and across the cuts
        lv=env(a,s)[0]
        for e in sorted(set(a[:,3])):
            w=a[:,3]==e; b=a[w&(a[:,7]==0)]; l=lv[w&(a[:,7]==0)]
            cut=np.diff(l)>0; dp=np.diff(b[:,4]);du=np.diff(b[:,6])
            print('  since',T(e),'across cuts: dp %.0f du %.0f ratio %.4f | inside: dp %.0f du %.0f ratio %.4f'%(dp[cut].sum(),du[cut].sum(),dp[cut].sum()/max(du[cut].sum(),1e-9),dp[~cut].sum(),du[~cut].sum(),dp[~cut].sum()/du[~cut].sum()))
    a=load('/tmp/usage-scale/p-0.csv')
    for name,keep in (('without the 11-25 tail',a[:,3]>a[:,3].min()),('A only',a[:,3]==sorted(set(a[:,3]))[1]),('B only',a[:,3]==a[:,3].max())):
        b=a[keep]; s=rounds(b,False); print(name,'final %.5f end else %.1f'%(s,env(b,s)[1][-1]))
