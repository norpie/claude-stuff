import sqlite3,datetime as D,bisect,collections
import numpy as np
from scipy.optimize import nnls
c=sqlite3.connect('file:/tmp/usage-backtest/usage-1210.db?mode=ro',uri=True)
us=lambda s:int(D.datetime.fromisoformat(s+'+00:00').timestamp()*1e6)
W={'A':('2026-11-29 23:52','2026-12-02 23:00'),'B':('2026-12-02 23:00','2026-12-09 23:00')}
price={'claude-fable-5-2':8,'claude-fable-5-1':10,'claude-opus-5-5':4,'claude-sonnet-5-5':2,'claude-haiku-5-5':.1}
def pr(m):
    for k,v in price.items():
        if k in m:return v
    return 10 if 'fable' in m else 3 if 'sonnet' in m else 1 if 'haiku' in m else 5
fam=lambda m:next((f for f in('fable','opus','sonnet','haiku') if f in m),m)
K=['in','out','w5','w1','rd'];mult=[1,5,1.25,2,.1]
data={}
for n,(a,b) in W.items():
    a,b=us(a),us(b)
    rows=c.execute('select minute,model,input,output,cache_write_5m,cache_write_1h,cache_read from token_buckets where minute>=? and minute<? order by minute',(a,b)).fetchall()
    tot=collections.defaultdict(lambda:np.zeros(5))
    for r in rows: tot[r[1]]+=np.array(r[2:],float)*mult*pr(r[1])/1e6
    print(n,'weighted $ per model by kind',K)
    for m,v in sorted(tot.items(),key=lambda x:-x[1].sum()): print('  ',m,np.round(v,1),round(v.sum(),1))
    rd=c.execute("select s.fetched_at,l.percent from snapshots s join limit_readings l on l.snapshot_id=s.id where l.kind='weekly_all' and s.fetched_at>? and s.fetched_at<? order by 1",(a,b)).fetchall()
    # midpoint of the two readings around each step
    st=[];last=None
    for t,p in rd:
        if last and p>last[1]: st.append(((last[0]+t)/2,p-0.5*(0 if p-last[1]==1 else p-last[1]-1)))
        last=(t,p)
    data[n]=(a,rows,st); print('  steps',len(st),'last',last[1])
def feats(n,key,nk):
    a,rows,st=data[n]
    T=[r[0] for r in rows]; M=np.zeros((len(rows)+1,nk))
    for i,r in enumerate(rows):
        for j,x in enumerate(r[2:]):
            k=key(r[1],j)
            if k is not None: M[i+1,k]+=x*mult[j]*pr(r[1])/1e6
    C=M.cumsum(0)
    return np.array([C[bisect.bisect_left(T,t)] for t,_ in st]),np.array([p for _,p in st],float)
def run(title,key,names):
    print('\n'+title)
    for ns in(('A',),('B',),('A','B')):
        X=[];y=[]
        for n in ns:
            f,p=feats(n,key,len(names)); X.append(np.diff(f,axis=0));y.append(np.diff(p))
        # cumulative form, one free offset per window
        Xc=[];yc=[]
        for i,n in enumerate(ns):
            f,p=feats(n,key,len(names)); o=np.zeros((len(p),2*len(ns)));o[:,2*i]=1;o[:,2*i+1]=-1
            Xc.append(np.hstack([f,o]));yc.append(p)
        co,r=nnls(np.vstack(Xc),np.concatenate(yc)); q=len(names)
        print('  ','+'.join(ns),dict(zip(names,np.round(co[:q],4))),'offset',np.round(co[q::2]-co[q+1::2],2),'rms %.2f'%(r/np.sqrt(len(np.concatenate(yc)))))
        cd,r=nnls(np.vstack(X),np.concatenate(y)); print('      by steps',dict(zip(names,np.round(cd,4))),'rms %.2f'%(r/np.sqrt(len(np.concatenate(y)))))
F=lambda m:fam(m)=='fable'
run('one scale',lambda m,j:0,['all'])
run('fable / rest',lambda m,j:0 if F(m) else 1,['fable','rest'])
run('fable / opus / sonnet+haiku',lambda m,j:0 if F(m) else 1 if fam(m)=='opus' else 2,['fable','opus','son+hai'])
run('fable / rest by kind',lambda m,j:0 if F(m) else [1,1,2,3,4][j],['fable','in+out','w5','w1','read'])
run('fable / rest: new tokens vs reads',lambda m,j:0 if F(m) else (2 if j==4 else 1),['fable','new','read'])
