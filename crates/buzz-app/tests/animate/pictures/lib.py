import re,struct,zlib,sys
def load(p):
    b=open(p,'rb').read(); L={}
    for m in re.finditer(b'PK\x01\x02',b):
        p=m.start(); meth,=struct.unpack_from('<H',b,p+10); cs,us,nl,xl,cl=struct.unpack_from('<IIHHH',b,p+20); off,=struct.unpack_from('<I',b,p+42); name=b[p+46:p+46+nl].decode('utf8','replace')
        if name.endswith('.xml'):
            n2,x2=struct.unpack_from('<HH',b,off+26); d=b[off+30+n2+x2:off+30+n2+x2+cs]; 
            try: L[name]=(zlib.decompress(d,-15) if meth==8 else d).decode('utf8','replace')
            except Exception: pass
    return L
