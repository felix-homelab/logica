# Draws wiring-back.svg and wiring-front.svg from the pin tables in README.md, next to this file.
# Run it after a change to those tables: python3 bench/weact-h743/draw.py
# It stops when a table row does not match the names printed on the board. Python's own library only.
import re
from html import escape as esc
from pathlib import Path
here=Path(__file__).resolve().parent
plan=(here/'README.md').read_text(encoding='utf-8')
# names printed on the back, read from the maker's photo, pin 1..44
P1="GND 5V E1 E0 B9 B8 B7 B6 B5 B4 B3 D7 D6 D5 D4 D3 D2 D1 D0 C12 C11 C10 A15 A12 A11 A10 A9 A8 C9 C8 C7 C6 D15 D14 D13 D12 D11 D10 D9 D8 B15 B14 B13 B12".split()
P2="GND 3V3 E2 E3 E4 E5 E6 VB C13 NR C0 C1 C2 C3 GND V+ A0 A1 A2 A3 A4 A5 A6 A7 C4 C5 B0 B1 B2 E7 E8 E9 E10 E11 E12 E13 E14 E15 B10 B11 3V3 5V GND GND".split()
assert len(P1)==len(P2)==44
name={(1,i+1):n for i,n in enumerate(P1)}|{(2,i+1):n for i,n in enumerate(P2)}
use={}
for ch,chip,h,p,pr in re.findall(r'^\| (\d+) \| P([A-E]\d+) \| P([12]) (\d+) \| `(\w+)` \|',plan,re.M):
    k=(int(h),int(p)); assert name[k]==pr==chip,(k,pr,chip,name[k]); ch=int(ch)
    use[k]=(f'IN{ch}',f'g{ch//4}')
assert len(use)==32
dest={'PWM input 0':('PWM out P0','pwm'),'PWM input 1':('PWM out P1','pwm'),'PWM input 2':('PWM out P2','pwm'),'PWM input 3':('PWM out P3','pwm'),
 'JTAG TCK':('JTAG TCK','jtag'),'JTAG TDO':('JTAG TDO','jtag'),'JTAG TMS':('JTAG TMS','jtag'),'JTAG TDI':('JTAG TDI','jtag'),
 'Analogue level':('Voltage out','dac'),'Console, in':('Console TX','con')}
for what,chip,h,p,pr in re.findall(r'^\| ([^|]+?) \| P([A-E]\d+) \| P([12]) (\d+) \| `(\w+)` \|',plan,re.M):
    if what.isdigit(): continue
    k=(int(h),int(p)); assert name[k]==pr==chip,(k,pr); assert k not in use
    for d,v in dest.items():
        if what.startswith(d): use[k]=v
assert len(use)==32+10,len(use)
for k,n in name.items():
    if n=='5V': use[k]=('5 V: NO WIRE','bad')
    elif n in('3V3','V+','VB'): use[k]=('supply: leave open','off')
of={u[0]:name[k] for k,u in use.items()}
use[(2,43)]=('GROUND, first','gnd'); use[(2,44)]=('ground','gnd')
use[(1,1)]=('ground, 5 V beside it!','gnd'); use[(2,15)]=('ground, by V+!','gnd')

C={'g0':'#1d4ed8','g1':'#0f766e','g2':'#4d7c0f','g3':'#7e22ce','g4':'#7c3f12','g5':'#be185d','g6':'#a16207','g7':'#475569','pwm':'#ea580c',
 'jtag':'#111827','dac':'#111827','con':'#111827','gnd':'#111827','bad':'#dc2626','off':'#9aa1ab'}
HOLLOW={'jtag','dac','con'}
W,H=1500,1830; TOP=500; ST=46
def view(back):
    o=[]; a=o.append
    def t(x,y,s,sz=16,f='#1b2430',w=400,an='start'): a(f'<text x="{x}" y="{y}" font-size="{sz}" fill="{f}" font-weight="{w}" text-anchor="{an}">{esc(s)}</text>')
    def pin(x,y,w,h,n,k,sz=16):
        hol=k in HOLLOW; c=C.get(k,'#d3d8df'); fg=c if hol else '#fff' if k else '#59616c'
        a(f'<rect x="{x-w/2}" y="{y-h/2}" width="{w}" height="{h}" rx="5" fill="{"#fff" if hol else c}" stroke="{c}" stroke-width="2"/>'); t(x,y+sz*0.36,n,sz,fg,700,'middle')
    a(f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}" font-family="Helvetica,Arial,sans-serif"><rect width="{W}" height="{H}" fill="#fff"/>')
    t(40,50,'STM32H743 test board to FNIRSI DLA-32 Plus',32,w=700)
    # the analyser's port, order as printed on it (manual V1.2, page 05)
    t(40,92,'1. The port of the DLA, seen from outside with the numbers above the pins',20,w=700)
    order=['P3','P2','P1','P0']+[str(n) for n in range(31,-1,-1)]
    cw=38; x0=(W-36*cw)/2+cw/2
    a(f'<rect x="{x0-cw/2-12}" y="106" width="{36*cw+24}" height="176" rx="14" fill="#eef1f5" stroke="#1b2430" stroke-width="2.5"/>')
    for g in range(9):
        k='pwm' if g==0 else f'g{8-g}'; gx=x0-cw/2+g*4*cw; hi=31-(g-1)*4
        a(f'<rect x="{gx+3}" y="116" width="{4*cw-6}" height="156" rx="9" fill="#fff" stroke="{C[k]}" stroke-width="2.5"/>')
        t(gx+2*cw,139,'PWM outputs' if g==0 else f'IN{hi} to IN{hi-3}',16,C[k],700,'middle')
    for i,n in enumerate(order):
        x=x0+i*cw; k='pwm' if n[0]=='P' else f'g{int(n)//4}'; b=of['PWM out '+n if n[0]=='P' else 'IN'+n]
        pin(x,168,33,30,n,k,15)
        a(f'<path d="M{x} 187v42m-5 -8l5 8l5 -8" fill="none" stroke="{C[k]}" stroke-width="2"/>')
        t(x,254,b,15.5,C[k],700,'middle')
    t(40,312,'Each box is one connector with four channels. The name under each arrow is the pin on the STM32 board below.',16)
    t(40,338,'The port has two rows of pins, and the manual does not say what each row carries. With everything unplugged, find the ground pins with a meter: no signal on them.',16,'#dc2626')
    t(40,392,'2. The '+('BACK of the STM32 board: the side with the printed pin names' if back else 'FRONT of the STM32 board: the side with the display and buttons')+', USB socket at the bottom',20,'#dc2626',700)
    t(40,418,'From the other side, left and right are swapped. '+('Always go by the printed name.' if back else 'The names are printed on the back only: check there before you plug in a wire.'),16,'#4b5563')
    bx,bw=300,900; by=TOP-60; bh=22*ST+130
    a(f'<rect x="{bx}" y="{by}" width="{bw}" height="{bh}" rx="22" fill="#eef1f5" stroke="#1b2430" stroke-width="2.5"/>')
    left=1 if back else 2
    for h,side in((left,'L'),(3-left,'R')):
        xo,xi=(345,405) if side=='L' else (1155,1095)
        t((xo+xi)/2,TOP-28,f'Header P{h}',18,w=700,an='middle')
        for r in range(22):
            y=TOP+r*ST+10
            for odd in(True,False):
                p=2*r+(1 if odd else 2); n=name[(h,p)]; outer=(odd==(h==1)); x=xo if outer else xi
                u=use.get((h,p)); k=u[1] if u else None
                pin(x,y,48,32,n,k)
                if not u: continue
                right=(side=='L' and not outer) or (side=='R' and outer); d=1 if right else -1
                a(f'<line x1="{x+d*28}" y1="{y}" x2="{x+d*40}" y2="{y}" stroke="{C[k]}" stroke-width="3"/>')
                a(f'<text x="{x+d*48}" y="{y+6}" font-size="17" text-anchor="{"start" if right else "end"}" fill="{C[k]}" font-weight="700">{esc(u[0])}<tspan font-size="12" font-weight="400" fill="#6b7280" dx="6">pin {p}</tspan></text>')
    cx=618; y=TOP+34
    def notes(y,title,lines,col='#1b2430'):
        a(f'<rect x="{cx}" y="{y}" width="264" height="{40+len(lines)*21}" rx="10" fill="#fff" stroke="#c9d0d9"/>'); t(cx+14,y+27,title,17,col,700)
        for i,s in enumerate(lines): t(cx+14,y+50+i*21,s,14.5)
        return y+58+len(lines)*21
    y=notes(y,'Colours',['Each colour is one connector with','four channels. Orange: the PWM','outputs P0 to P3.'])
    y=notes(y,'Connectors on both headers',['IN16 to IN19: two pins on each','header. IN20 to IN23 and','IN24 to IN27: all on header P2.'])
    y=notes(y,'Before wiring',['1. The test program is on the board.','2. Only USB plugged in: send HELD.','3. IN4 must not read low.','4. Unplug both, 4 grounds first.'])
    y=notes(y,'PWM outputs P0 to P3',['Connect them only to C6, C7, B7','and A15, never also to IN0 to IN3','while the board drives those.'])
    y=notes(y,'Threshold test',['A5 (voltage out) feeds DLA inputs','IN16 and IN24. Unplug the wires','at E0 and E8 first.'])
    y=notes(y,'JTAG and console (optional)',['On the small DLA connectors P1','and P5 inside the case. Measure','each pin first: at most 3.3 V.','TDI is the pin without a label.'])
    assert y<by+bh-60,(y,by+bh)
    a(f'<rect x="675" y="{by+bh-46}" width="150" height="62" rx="10" fill="#aab2bd" stroke="#1b2430" stroke-width="2"/>'); t(750,by+bh-8,'USB-C',18,w=700,an='middle')
    yb=by+bh+72; a(f'<rect x="40" y="{yb-30}" width="{W-80}" height="112" rx="12" fill="#fdecec" stroke="#dc2626" stroke-width="2"/>')
    t(60,yb,'Never connect 5 V or any other supply pin. Cover the two 5V pins with tape. No pin of this board may get more than 3.3 V.',18,'#dc2626',700)
    t(60,yb+30,'All 32 inputs: 36 wires, 32 signals and FOUR grounds, spread along the port. With one ground wrong pulses were seen. Grey pins stay open.',17)
    t(60,yb+58,'WeAct Logic Analyzer V2: grounds and D0 to D15 only, the same names on both boards. Set its input level to 3.3 V first.',17)
    t(40,yb+112,'Drawn from the tables in bench/weact-h743/README.md and FNIRSI manual V1.2, page 05. The four grounds and IN0 to IN31 have been wired and checked. Not to scale.',14,'#6b7280')
    assert yb+120<H,(yb+120,H)
    a('</svg>'); return '\n'.join(o)
for b,f in((True,'back'),(False,'front')):
    (here/f'wiring-{f}.svg').write_text(view(b)+'\n',encoding='utf-8')
print('ok')
