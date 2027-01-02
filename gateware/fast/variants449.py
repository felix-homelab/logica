# SPDX-License-Identifier: Apache-2.0
# tmp/449: writes the build scripts and constraints that differ from the design in one setting of the input pins
import pathlib,sys
h=pathlib.Path(__file__).parent; f=(h/'constraints/fast_memory.fdc').read_text(); b=(h/'build_needed.tcl').read_text()
def pins(k,v='TRUE'): return ''.join(f'define_attribute {{p:input_a[{i}]}} {{{k}}} {{{v}}}\n' for i in range(32))
V={'both-pulldown':(pins('PAP_IO_PULLDW'),'PULLDOWN'),'shys':(pins('PAP_IO_HYS_DRIVE_MODE','SHYS_II'),'UNUSED'),'lvttl':(None,'UNUSED'),'control':('', 'UNUSED'),'none':(pins('PAP_IO_NONE'),'UNUSED'),'pulldown':(pins('PAP_IO_PULLDW'),'UNUSED'),'keeper':(pins('PAP_IO_KPR'),'UNUSED'),
   'unused-pulldown':('','PULLDOWN'),'unused-keeper':('','KEEPER'),'unused-pullup':('','PULLUP'),'hys':(pins('PAP_IO_HYS_DRIVE_MODE','NOHYS'),'UNUSED'),'pullup':(pins('PAP_IO_PULLUP'),'UNUSED')}
for n,(x,u) in V.items():
    g=f
    if x is None:   # another 3.3 V input standard
        import re; g=re.sub(r'(\{p:input_a\[\d+\]\} \{PAP_IO_STANDARD\}) \{LVCMOS33\}',r'\1 {LVTTL33}',f); x=''; assert g.count('LVTTL33')==32
    (h/f'constraints/v449_{n}.fdc').write_text(g+'\n'+x)
    t=b.replace('constraints/fast_memory.fdc',f'constraints/v449_{n}.fdc').replace('-unused_io_status UNUSED',f'-unused_io_status {u}'); assert t!=b
    (h/f'v449_{n}.tcl').write_text(t)
