src=open('fit2.py').read().split("models={")[0]; exec(src)
for rm in(.1,.04,.033,.03):
    mult[4]=rm
    for n in('A','B'):
        f,p=feats(n,lambda m,j:0 if F(m) else 1,2)
        X=np.hstack([f,np.ones((len(p),1)),-np.ones((len(p),1))]); co,r=nnls(X,p)
        co0,r0=nnls(f,p)
        P(rm,n,'offset %.2f'%(co[2]-co[3]),'| no offset: scale %.4f fable x%.2f rms %.2f, unexplained at end %.2f'%(co0[1],co0[0]/co0[1],r0/np.sqrt(len(p)),p[-1]-f[-1]@co0))
