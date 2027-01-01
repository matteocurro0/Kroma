"""SCUNet as ONNX, for tiles of 256: the same calculation, in at most four dimensions, as NPUs want.

    python3 -I tools/grana_onnx.py scunet_color_real_psnr.pth grana.onnx

from the root of the repository, with `numpy` and `onnx`. Writes `grana.onnx`, whole, to try it, and
`crates/kroma-motore/modelli/grana.senza`, which is the same file without the weights: what is
between them, and where each is in the published file. The app puts the two together
(`src/grana.rs`). The weights are in the release v1.0 of https://github.com/cszn/KAIR.
"""
import io
import pickle
import struct
import sys
import zipfile

import numpy as np
import onnx
from onnx import helper as H, numpy_helper as N, TensorProto as T

def leggi(p):
    z=zipfile.ZipFile(p); pk=[n for n in z.namelist() if n.endswith('data.pkl')]
    if not pk: raise SystemExit('legacy format')
    base=pk[0][:-len('data.pkl')]
    T={'FloatStorage':'<f4','HalfStorage':'<f2','LongStorage':'<i8'}
    def rebuild(st,off,size,stride,*a):
        dt,key=st; i=z.getinfo(base+'data/'+key); raw=z.read(i)
        assert i.compress_type==0
        n=int(np.prod(size)); a=np.frombuffer(raw,dt)
        f=open(p,'rb'); f.seek(i.header_offset+26); h=f.read(4); start=i.header_offset+30+h[0]+256*h[1]+h[2]+256*h[3]
        exp=[1]*len(size)
        for k in range(len(size)-2,-1,-1): exp[k]=exp[k+1]*size[k+1]
        cont=tuple(exp)==tuple(stride) or n<=1
        arr=np.lib.stride_tricks.as_strided(a[off:],size,[s*a.itemsize for s in stride]).copy()
        return dict(a=arr,cont=cont,pos=start+off*a.itemsize,dt=dt)
    class U(pickle.Unpickler):
        def find_class(self,m,n):
            if n=='_rebuild_tensor_v2': return rebuild
            if n=='OrderedDict': import collections; return collections.OrderedDict
            if n in T: return T[n]
            raise pickle.UnpicklingError(m+'.'+n)
        def persistent_load(self,pid): return (pid[1],pid[2])
    return U(io.BytesIO(z.read(pk[0]))).load()

d=leggi(sys.argv[1]); L=256; out=sys.argv[2]
nodes=[]; inits=[]; fatti={}; pesi=[]; k=[0]
def nuovo(): k[0]+=1; return f"t{k[0]}"
def op(t,ins,n=1,**a):
    o=[nuovo() for _ in range(n)]; nodes.append(H.make_node(t,ins,o,**a)); return o[0] if n==1 else o
def cost(v,t):
    v=np.asarray(v,t); key=(v.shape,v.dtype.str,v.tobytes())
    if key not in fatti:
        fatti[key]=nuovo(); inits.append(N.from_array(v,fatti[key]))
    return fatti[key]
I=lambda *v: cost(v,np.int64)
F=lambda v: cost(v,np.float32)
def w(nome):
    x=d[nome]; a=x['a']
    if nome.endswith('relative_position_params'):
        a=a.transpose(1,2,0) # as it lies in memory
    a=np.ascontiguousarray(a); n='p%d'%len(pesi)
    inits.append(N.from_array(a.astype(np.float16),n)); pesi.append((nome,x['pos'],a.size))
    return op('Cast',[n],to=T.FLOAT)
def lin(x,p): return op('Add',[op('MatMul',[x,op('Transpose',[w(p+'.weight')],perm=[1,0])]),w(p+'.bias')])
def conv(x,p,k_,bias=True,s=1): return op('Conv',[x,w(p+'.weight')]+([w(p+'.bias')] if bias else []),kernel_shape=[k_,k_],pads=[k_//2 if s==1 else 0]*4,strides=[s,s])
def taglia(x,a,b,ax): return op('Slice',[x,I(a),I(b),I(ax)])
def gira(x,s,n):
    for ax in (1,2):
        s_=s%n
        x=op('Concat',[taglia(x,s_,n,ax),taglia(x,0,s_,ax)],axis=ax)
    return x
c8=np.array([[i,j] for i in range(8) for j in range(8)]); rel=c8[:,None]-c8[None]+7; indice=(rel[...,0]*15+rel[...,1]).astype(np.int64)
masch={}
def maschera(n):
    if n not in masch:
        q=n//8; alto=(c8[:,0]<4); lato=(c8[:,1]<4)
        r=alto[:,None]!=alto[None]; c=lato[:,None]!=lato[None]
        m=np.zeros((4,1,64,64),np.float32); m[1][0][c]=-1e4; m[2][0][r]=-1e4; m[3][0][r|c]=-1e4
        idx=np.array([(2 if i==q-1 else 0)+(1 if j==q-1 else 0) for i in range(q) for j in range(q)],np.int64)
        masch[n]=op('Gather',[F(m),cost(idx,np.int64)],axis=0)
    return masch[n]
def blocco(x,p,C,n,sw):
    # x: 1 C n n
    y=op('Transpose',[x],perm=[0,2,3,1])
    a=op('LayerNormalization',[y,w(p+'.ln1.weight'),w(p+'.ln1.bias')],axis=-1,epsilon=1e-5)
    if sw: a=gira(a,4,n)
    q,h=n//8,C//32; nw=q*q
    a=op('Reshape',[a,I(q,8,q,8*C)]); a=op('Transpose',[a],perm=[0,2,1,3]); a=op('Reshape',[a,I(nw,64,C)])
    z=lin(a,p+'.msa.embedding_layer')
    z=op('Split',[z,I(C,C,C)],3,axis=-1)
    Q,K,V=[op('Transpose',[op('Reshape',[t,I(nw,64,h,32)])],perm=pm) for t,pm in zip(z,([0,2,1,3],[0,2,3,1],[0,2,1,3]))]
    s=op('Mul',[op('MatMul',[Q,K]),F(np.float32(32**-.5))])
    b=op('Reshape',[w(p+'.msa.relative_position_params'),I(225,h)])
    b=op('Gather',[b,cost(indice.reshape(-1),np.int64)],axis=0)
    b=op('Reshape',[op('Transpose',[b],perm=[1,0]),I(1,h,64,64)])
    if sw: b=op('Add',[b,maschera(n)])
    s=op('Softmax',[op('Add',[s,b])],axis=-1)
    o=op('Reshape',[op('Transpose',[op('MatMul',[s,V])],perm=[0,2,1,3]),I(nw,64,C)])
    o=lin(o,p+'.msa.linear')
    o=op('Reshape',[o,I(q,q,8,8*C)]); o=op('Transpose',[o],perm=[0,2,1,3]); o=op('Reshape',[o,I(1,n,n,C)])
    if sw: o=gira(o,-4,n)
    y=op('Add',[y,o])
    m=op('LayerNormalization',[y,w(p+'.ln2.weight'),w(p+'.ln2.bias')],axis=-1,epsilon=1e-5)
    m=lin(m,p+'.mlp.0')
    e=op('Add',[op('Erf',[op('Div',[m,F(np.float32(2**.5))])]),F(np.float32(1))])
    m=op('Mul',[op('Mul',[m,e]),F(np.float32(.5))])
    y=op('Add',[y,lin(m,p+'.mlp.2')])
    return op('Transpose',[y],perm=[0,3,1,2])
def ctb(x,p,C,n,sw):
    a=conv(x,p+'.conv1_1',1); cx,tx=op('Split',[a,I(C,C)],2,axis=1)
    y=conv(op('Relu',[conv(cx,p+'.conv_block.0',3,False)]),p+'.conv_block.2',3,False)
    cx=op('Add',[y,cx]); tx=blocco(tx,p+'.trans_block',C,n,sw and 256*n//L>8)
    return op('Add',[x,conv(op('Concat',[cx,tx],axis=1),p+'.conv1_2',1)])
up=lambda x,p: op('ConvTranspose',[x,w(p+'.weight')],kernel_shape=[2,2],strides=[2,2])
x1=conv('foto','m_head.0',3,False); x=x1; salti=[x1]; C=32; n=L
for l in (1,2,3):
    for i in range(4): x=ctb(x,f'm_down{l}.{i}',C,n,i%2)
    x=conv(x,f'm_down{l}.4',2,False,2); C*=2; n//=2; salti.append(x)
for i in range(4): x=ctb(x,f'm_body.{i}',C,n,i%2)
for l in (3,2,1):
    x=up(op('Add',[x,salti.pop()]),f'm_up{l}.0'); C//=2; n*=2
    for i in range(4): x=ctb(x,f'm_up{l}.{i+1}',C,n,i%2)
x=op('Add',[x,salti.pop()])
x=conv(x,'m_tail.0',3,False); nodes[-1].output[0]='pulita'
assert len(pesi)==len(d),(len(pesi),len(d))
g=H.make_graph(nodes,'scunet',[H.make_tensor_value_info('foto',T.FLOAT,[1,3,L,L])],[H.make_tensor_value_info('pulita',T.FLOAT,[1,3,L,L])],inits)
m=H.make_model(g,opset_imports=[H.make_opsetid('',17)],ir_version=8); onnx.checker.check_model(m,full_check=True)
b=m.SerializeToString(); open(out,'wb').write(b)
# The same file without the weights: what is between them, and where each is in the published file.
pos=0; t=b'';
by={i.name:i.raw_data for i in inits}
for i,(nome,p,c) in enumerate(pesi):
    r=by['p%d'%i]; q=b.index(r,pos); t+=struct.pack('<III',q-pos,p,c)+b[pos:q]; pos=q+len(r)
t+=struct.pack('<III',len(b)-pos,0,0)+b[pos:]
open('crates/kroma-motore/modelli/grana.senza','wb').write(t)
