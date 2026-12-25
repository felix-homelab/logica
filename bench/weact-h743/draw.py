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
    use[k]=(f'IN{ch}','a' if ch<16 else 'b' if ch<26 else 'c')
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
use[(2,43)]=('GROUND, first','gnd'); use[(2,44)]=('second ground','gnd')
C={'a':'#1f5fbf','b':'#0b7d74','c':'#7a3fb0','pwm':'#c2560a','jtag':'#b01657','dac':'#8a6a00','con':'#4b5563','gnd':'#111827','bad':'#c81e1e','off':'#9aa1ab'}
W,H=1500,1500; TOP=190; ST=46
def view(back):
    o=[]; a=o.append
    def t(x,y,s,sz=16,f='#1b2430',w=400,an='start'): a(f'<text x="{x}" y="{y}" font-size="{sz}" fill="{f}" font-weight="{w}" text-anchor="{an}">{esc(s)}</text>')
    a(f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}" font-family="Helvetica,Arial,sans-serif"><rect width="{W}" height="{H}" fill="#fff"/>')
    t(40,52,'STM32H743 test board to FNIRSI DLA-32 Plus',32,w=700)
    t(40,86,('BACK of the board: the side with the printed pin names' if back else 'FRONT of the board: the side with the display and buttons')+', USB socket at the bottom',20,'#c81e1e',700)
    t(40,114,'P1 and P2 on this board are its two pin headers. From the other side, left and right are swapped. '+('Check the printed name before you plug in a wire.' if back else 'The names are printed on the back only: check there before you plug in a wire.'),17,'#4b5563')
    bx,bw=300,900; a(f'<rect x="{bx}" y="140" width="{bw}" height="{22*ST+130}" rx="22" fill="#eef1f5" stroke="#1b2430" stroke-width="2.5"/>')
    left=1 if back else 2
    for h,side in((left,'L'),(3-left,'R')):
        # columns: outer, inner
        xo,xi=(345,405) if side=='L' else (1155,1095)
        outer_odd=(h==1)   # P1 has odd numbers outside, P2 inside
        t((xo+xi)/2,168,f'P{h}',22,w=700,an='middle')
        for r in range(22):
            y=TOP+r*ST+14
            for odd in(True,False):
                p=2*r+(1 if odd else 2); n=name[(h,p)]; outer=(odd==outer_odd); x=xo if outer else xi
                u=use.get((h,p)); col=C[u[1]] if u else '#d3d8df'; fg='#fff' if u else '#59616c'
                shape=f'<rect x="{x-24}" y="{y-16}" width="48" height="32" rx="6" fill="{col}"/>'
                a(shape); t(x,y+6,n,16,fg,700,'middle')
                if not u: continue
                lab=u[0]; pin=f'pin {p}'
                right=(side=='L' and not outer) or (side=='R' and outer)
                x0=x+(28 if right else -28); x1=x0+(14 if right else -14)
                a(f'<line x1="{x0}" y1="{y}" x2="{x1}" y2="{y}" stroke="{col}" stroke-width="3"/>')
                xt=x1+(6 if right else -6); an='start' if right else 'end'
                a(f'<text x="{xt}" y="{y+6}" font-size="17" text-anchor="{an}" fill="{col}" font-weight="700">{esc(lab)}<tspan font-size="12" font-weight="400" fill="#6b7280" dx="6">{pin}</tspan></text>')
    # centre: legend
    cx=618; y=236
    def box(y,h): a(f'<rect x="{cx}" y="{y}" width="264" height="{h}" rx="10" fill="#fff" stroke="#c9d0d9"/>')
    box(y,262); t(cx+14,y+28,'Colours',17,w=700)
    for i,(k,s) in enumerate([('a','IN0 to IN15'),('b','IN16 to IN25'),('c','IN26 to IN31'),('pwm','DLA PWM outputs P0 to P3'),('jtag','JTAG, small DLA connector P1'),('dac','voltage for the threshold test'),('con','DLA connector P5, TX'),('gnd','ground: DLA input connector')]):
        yy=y+42+i*27; a(f'<rect x="{cx+14}" y="{yy}" width="20" height="18" rx="4" fill="{C[k]}"/>'); t(cx+42,yy+15,s,14.5)
    def notes(y,title,lines,col='#1b2430'):
        box(y,40+len(lines)*21); t(cx+14,y+27,title,17,col,700)
        for i,s in enumerate(lines): t(cx+14,y+50+i*21,s,14.5)
        return y+54+len(lines)*21
    y=notes(512,'Grey pins',['Leave them open. The display,','button and flash chips use some.'])
    y=notes(y,'Before wiring',['1. Flash the program first.','2. Only USB plugged in: send HELD.','    If IN4 reads low, stop and ask.','3. Unplug both, ground first.'])
    y=notes(y,'DLA PWM outputs P0 to P3',['Connect them only to C6, C7, B7','and A15, never also to IN0 to IN3','while the board drives those.'])
    y=notes(y,'Threshold test',['A5 (voltage out) feeds DLA inputs','IN16 and IN24. Unplug the wires','at E0 and E8 first.'])
    y=notes(y,'JTAG and console',['Optional. First measure each DLA','pin: it must not exceed 3.3 V.','TDI is the pin without a label','on the DLA connector P1.'])
    assert y<TOP+22*ST+40,y
    a(f'<rect x="{675}" y="{140+22*ST+130-52}" width="150" height="66" rx="10" fill="#aab2bd" stroke="#1b2430" stroke-width="2"/>'); t(750,140+22*ST+130-13,'USB-C',18,w=700,an='middle')
    yb=1370; a(f'<rect x="40" y="{yb-28}" width="{W-80}" height="112" rx="12" fill="#fdecec" stroke="#c81e1e" stroke-width="2"/>')
    t(60,yb,'Never connect 5 V or any other supply pin. Cover the two 5V pins with tape. No pin of this board may get more than 3.3 V.',18,'#c81e1e',700)
    t(60,yb+30,'Minimum for all 32 inputs: 33 wires (32 signals and ground). The PWM, JTAG, console and voltage wires can be added later.',17)
    t(60,yb+58,'WeAct Logic Analyzer V2: ground and D0 to D15 only, the same names on both boards. Set its input level to 3.3 V first.',17)
    t(40,1480,'Drawn from the tables in bench/weact-h743/README.md. Not yet tried on a real board. Not to scale.',14,'#6b7280')
    a('</svg>'); return '\n'.join(o)
for b,f in((True,'back'),(False,'front')):
    (here/f'wiring-{f}.svg').write_text(view(b)+'\n',encoding='utf-8')
print('ok',len(use))
