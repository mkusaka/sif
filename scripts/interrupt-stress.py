"""Interrupt a command run by execute() over and over, and count how often the finder comes back.

Usage: python3 scripts/interrupt-stress.py <binary>... (needs bash and a Unix PTY)
"""
import os,pty,sys,time,select,fcntl,termios,struct
from concurrent.futures import ProcessPoolExecutor
def trial(a):
    b,delay=a
    pid,fd=pty.fork()
    if pid==0:
        os.environ.update(TERM='xterm-256color',SHELL='/bin/bash',FZF_DEFAULT_OPTS='')
        os.execv('/bin/bash',['bash','-c',f"seq 100 | {b} --bind 'ctrl-l:execute:echo executing {{}}; sleep 100'; :"])
    fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack('HHHH',24,80,0,0)); buf=b'';st=0;t=time.time();at=0;res='start-timeout'
    while time.time()<t+8:
        if select.select([fd],[],[],.005)[0]:
            try:d=os.read(fd,65536)
            except OSError:res='exited';break
            buf+=d;n=d.count(b'\x1b[6n')
            if b'2004$p' in d: os.write(fd,b'\x1b[1;1R\x1b[?2004;2$y\x1b[1;1R')
            elif n: os.write(fd,b'\x1b[1;1R'*n)
        if st==0 and b'100/100' in buf: os.write(fd,b'\x0c');st=1;buf=b''
        elif st==1 and b'executing 1' in buf: st=2;at=time.time()
        elif st==2 and time.time()-at>=delay: os.write(fd,b'\x03');st=3;buf=b'';t=time.time()-4
        elif st==3 and b'100/100' in buf: res='ok';break
        if st==3: res='STUCK'
    if res=='STUCK':
        res+=' '+os.popen("ps -eo args= | grep -E '[s]leep 100|[e]cho executing' | sort | uniq -c | tr '\\n' ';'").read()[:120]
    try: os.kill(pid,9)
    except OSError: pass
    os.close(fd);os.waitpid(pid,0); return res
if __name__=='__main__':
    from collections import Counter
    for b in sys.argv[1:]:
        for d in (0,.001,.003,.01):
            with ProcessPoolExecutor(12) as e: print(b,d,dict(Counter(r for r in e.map(trial,[(b,d)]*120))),flush=True)
