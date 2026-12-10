import numpy as np, datetime as D
T=lambda s:D.datetime.fromtimestamp(s,D.timezone.utc).strftime('%m-%d %H:%M')
def load(f):
    a=np.loadtxt(f,delimiter=','); return a  # at,end,resets,since,percent,lower,usage,capped
def env(a,s,tol=1.0):
    lv=np.zeros(len(a));es=np.zeros(len(a));e=0;d=False;key=None
    for i,p in enumerate(a):
        k=(p[1],p[3])
        if k!=key: e=0;d=False;key=k
        x=p[4]-s*p[6]
        if not p[7] and x-tol>e: e=x-tol;d=True
        e=max(e,p[5]); lv[i]=e; es[i]=min(e+tol,p[4]) if d else e
    return lv,es
