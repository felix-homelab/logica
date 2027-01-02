# SPDX-License-Identifier: Apache-2.0
# tmp/449: a build of the needed design that pulls the input pins of MASK low once (rtl/pin_release.v).
# release449.py <name> <mask hex> <window, clocks of 20 ns> [duty sign [settle clocks]]
import pathlib,re,sys
h=pathlib.Path(__file__).parent; n,mask,win=sys.argv[1],int(sys.argv[2],16),int(sys.argv[3]); duty,sign=(sys.argv[4:6]+['384','0'])[:2]; settle=sys.argv[6] if len(sys.argv)>6 else '50_000'
t=(h/'rtl/fast_needed_top.v').read_text()
def sub(a,b):
    global t
    assert t.count(a)==1,a; t=t.replace(a,b)
sub('    input  wire [31:0] input_a,\n','    inout  wire [31:0] input_a,\n')
sub('    wire         wr_valid, wr_ready, rd_valid, rd_ready, empty;\n',f'''    wire         wr_valid, wr_ready, rd_valid, rd_ready, empty;

    // #449: the input pins low once, for {win} clocks of 20 ns
    localparam [31:0] RELEASED = 32'h{mask:08x};
    wire clk_own, pins_low;
    GTP_OSC_E1 #(.CLK_DIV(40)) own (.CLKOUT(clk_own), .EN(1'b1), .RST_N(1'b1));
    pin_release #(.SETTLE({settle}), .WINDOW({win})) pins (
        .clk_50m(clk_50m), .clk_own(clk_own), .steady(ready), .low(pins_low));
    genvar pin;
    generate
        for (pin = 0; pin < 32; pin = pin + 1) begin : released
            if (RELEASED[pin]) assign input_a[pin] = pins_low ? 1'b0 : 1'bz;
        end
    endgenerate
''')
sub("        .TAKES(3'd7) ",f"        .DUTY({duty}),\n        .SIGN({sign}),\n        .TAKES(3'd7) ")
(h/f'rtl/v449_{n}_top.v').write_text(t)
f=(h/'constraints/fast_memory.fdc').read_text()
for i in range(32):
    if mask>>i&1:
        a=f'{{p:input_a[{i}]}} {{PAP_IO_DIRECTION}} {{INPUT}}'; assert f.count(a)==1
        f=f.replace(a,a.replace('INPUT','INOUT')+f'\ndefine_attribute {{p:input_a[{i}]}} {{PAP_IO_DRIVE}} {{4}}\ndefine_attribute {{p:input_a[{i}]}} {{PAP_IO_SLEW}} {{SLOW}}')
g='-group [get_clocks {io_clk word_clk}]'; assert f.count(g)==1
f=f.replace('set_clock_groups','create_clock -name {own_clk} [get_pins {own:CLKOUT}] -period {50} -waveform {0 25}\nset_clock_groups').replace(g,g+' -group [get_clocks {own_clk}]')
(h/f'constraints/v449_{n}.fdc').write_text(f)
b=(h/'build_needed.tcl').read_text().replace('constraints/fast_memory.fdc',f'constraints/v449_{n}.fdc').replace('add_design "$here/rtl/fast_needed_top.v"',f'add_design "$here/rtl/v449_{n}_top.v"\nadd_design "$here/rtl/pin_release.v"')
(h/f'v449_{n}.tcl').write_text(b)
