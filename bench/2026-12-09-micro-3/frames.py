import re,subprocess,sys
out=subprocess.run(['arm-none-eabi-objdump','-d','--no-show-raw-insn','-C',sys.argv[1]],capture_output=True,text=True).stdout
frames={};cur=None;n=0;regs={}
for line in out.splitlines():
    m=re.match(r'^[0-9a-f]+ <(.*)>:$',line)
    if m: cur=m.group(1); n=0; regs={}; continue
    if cur is None: continue
    n+=1
    if n>16: continue
    m=re.search(r'\bsub(?:w|\.w)?\s+sp,\s*(?:sp,\s*)?#(\d+)',line)
    if m: frames[cur]=frames.get(cur,0)+int(m.group(1))
    m=re.search(r'\bmovw?(?:\.w)?\s+(r\d+|ip|lr),\s*#(\d+)',line)
    if m: regs[m.group(1)]=int(m.group(2))
    m=re.search(r'\bmovt\s+(r\d+|ip),\s*#(\d+)',line)
    if m: regs[m.group(1)]=regs.get(m.group(1),0)+(int(m.group(2))<<16)
    m=re.search(r'\bsub(?:\.w)?\s+sp,\s*(?:sp,\s*)?(r\d+|ip)\b',line)
    if m and m.group(1) in regs: frames[cur]=frames.get(cur,0)+regs[m.group(1)]
    m=re.search(r'vpush\s+\{([^}]*)\}',line)
    if m: frames[cur]=frames.get(cur,0)+4*len(m.group(1).split(','))*(2 if 'd' in m.group(1) else 1)
for name,size in sorted(frames.items(),key=lambda x:-x[1])[:int(sys.argv[2])]:
    print(f"{size:7d}  {name[:150]}")
