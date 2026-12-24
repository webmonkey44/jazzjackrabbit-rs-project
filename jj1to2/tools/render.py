#!/usr/bin/env python3
"""render.py LEVEL.j2l OUT.png [x0 y0 w h] (tiles): draw layers 8 to 4 of a
converted level from its .j2l/.j2t alone (checks the files, not the converter)"""
import struct,zlib,sys,os,zlib as Z
def streams(d):
    h=d[180:262]; sz=struct.unpack('<8i',h[50:82]); p=262; S=[]
    for i in range(4):
        S.append(zlib.decompress(d[p:p+sz[2*i]])); p+=sz[2*i]
    return S
lp=sys.argv[1]; L=streams(open(lp,'rb').read())
info=L[0]; ts=info[51:83].split(b'\0')[0].decode()
T=streams(open(os.path.join(os.path.dirname(lp),ts),'rb').read())
ti=T[0]; pal=[ti[i*4:i*4+3] for i in range(256)]
img=struct.unpack('<1024I',ti[1028+2048:1028+2048+4096])
alpha=struct.unpack('<1024I',ti[1028+2048+8192:1028+2048+8192+4096])
o=211+8192; used=info[o+40:o+48]; W=struct.unpack('<8i',info[o+48:o+80]); H=struct.unpack('<8i',info[o+112:o+144])
# animated tiles: the last 128 records of 137 bytes before the 512-byte tail;
# cells name them as 1024 - count + k (drawn here as their first frame)
na=struct.unpack('<H',info[11:13])[0]; statics=1024-na; ab=len(info)-512-128*137
first=[struct.unpack('<H',info[ab+k*137+9:ab+k*137+11])[0] for k in range(na)]
d=L[2]; dic=[struct.unpack('<4H',d[i:i+8]) for i in range(0,len(d),8)]
lay={}; p=0
for li in range(8):
    if not used[li]: continue
    rw=(W[li]+3)&~3; g=[]
    for y in range(H[li]):
        row=[]
        for x in range(0,rw,4):
            row+=dic[struct.unpack('<H',L[3][p:p+2])[0]]; p+=2
        g.append([first[t-statics] if t>=statics else t for t in row[:W[li]]])
    lay[li]=g
x0,y0,w,h=(int(v) for v in sys.argv[3:7]) if len(sys.argv)>6 else (0,0,40,20)
pix=bytearray(w*32*h*32*3)
PR=struct.unpack('<8I',info[o:o+32])
SX=struct.unpack('<8i',info[o+248:o+280]); SY=struct.unpack('<8i',info[o+280:o+312])
def tilepx(t,i):
    im=T[1][img[t]:img[t]+1024]; am=T[2][alpha[t]:alpha[t]+128]
    return pal[im[i]] if am[i>>3]>>(i&7)&1 else None
# layers 8..4 back to front, the camera's top-left at tile (x0, y0); a
# layer at speed s shows its pixel cam * s + screen (tiled if flagged)
cx,cy=x0*32,y0*32
for li in (7,6,5,4,3):
    if li not in lay: continue
    g=lay[li]; sx=SX[li]/65536.0; sy=SY[li]/65536.0
    tx_,ty_=PR[li]&1,PR[li]>>1&1
    lw,lh=len(g[0]),len(g)
    for Y in range(h*32):
        ly_=int(cy*sy)+Y
        if ty_: ly_%=lh*32
        elif ly_>=lh*32: continue
        row=g[ly_//32]
        for X in range(w*32):
            lx=int(cx*sx)+X
            if tx_: lx%=lw*32
            elif lx>=lw*32: continue
            t=row[lx//32]
            if t==0: continue
            c=tilepx(t,(ly_%32)*32+lx%32)
            if c:
                q=(Y*w*32+X)*3; pix[q:q+3]=c
def png(wd,ht,rgb):
    raw=b''.join(b'\0'+bytes(rgb[y*wd*3:(y+1)*wd*3]) for y in range(ht))
    ch=lambda t,b: struct.pack('>I',len(b))+t+b+struct.pack('>I',Z.crc32(t+b)&0xffffffff)
    return b'\x89PNG\r\n\x1a\n'+ch(b'IHDR',struct.pack('>IIBBBBB',wd,ht,8,2,0,0,0))+ch(b'IDAT',Z.compress(raw,9))+ch(b'IEND',b'')
open(sys.argv[2],'wb').write(png(w*32,h*32,pix))
