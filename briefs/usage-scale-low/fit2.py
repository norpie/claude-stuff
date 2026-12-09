exec(open('fit.py').read().split("F=lambda m")[0].replace("print(","(lambda *a,**k:None)("))
F=lambda m:fam(m)=='fable'
run0=run
def design(n,key,q): return feats(n,key,q)
import builtins; P=builtins.print
def fit(ns,key,q,off=True):
    Xc=[];yc=[]
    for i,n in enumerate(ns):
        f,p=feats(n,key,q);o=np.zeros((len(p),2*len(ns)));o[:,2*i]=1;o[:,2*i+1]=-1
        Xc.append(np.hstack([f,o]));yc.append(p)
    co,r=nnls(np.vstack(Xc),np.concatenate(yc));return co[:q],r/np.sqrt(len(np.concatenate(yc)))
models={
 'list price, fable own scale':(lambda m,j:0 if F(m) else 1,2),
 'fable, other new, other read':(lambda m,j:0 if F(m) else (2 if j==4 else 1),3),
 'one new + one read (all models)':(lambda m,j:1 if j==4 else 0,2),
 'fable new/read, other new/read':(lambda m,j:(0 if F(m) else 2)+(j==4),4),
}
for t,(k,q) in models.items():
    P('\n'+t)
    for a,b in(('A','B'),('B','A')):
        co,r=fit((a,),k,q); f,p=feats(b,k,q); e=f@co-p; e2=e-e.mean()
        P('  fit on',a,np.round(co,4),'rms %.2f'%r,'| on',b,'end error %.1f'%(e[-1]),'rms %.2f, shape only %.2f'%(np.sqrt((e**2).mean()),e2.std()))
    co,r=fit(('A','B'),k,q);P('  both',np.round(co,4),'rms %.2f'%r)
# read multiplier relative to input, same for all models, fable extra factor
P('\nread multiplier scan (shared by all models), fable factor free')
for rm in(.1,.08,.06,.05,.04,.033,.03,.025,.02,.01,0):
    mult[4]=rm
    out=[]
    for ns in(('A',),('B',),('A','B')):
        co,r=fit(ns,lambda m,j:0 if F(m) else 1,2); out.append('%s rms %.2f scale %.4f fable x%.2f'%('+'.join(ns),r,co[1],co[0]/co[1]))
    P('  ',rm,' | '.join(out))
