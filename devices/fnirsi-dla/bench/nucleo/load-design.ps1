# SPDX-License-Identifier: Apache-2.0
#
# Loads a design into the DLA's FPGA through the Nucleo bench program (JTAG LOAD).
# This REPLACES the design in the FPGA until the analyser's next power-up. Read
# ../nucleo.md, "Loading a design", before the first use.
#
#   powershell -File load-design.ps1 -File <design.bin> [-Port COM4] [-Slow]
#
# <design.bin> is the configuration data Pango Design Suite writes next to the .sbit file
# (gen_bit_stream -create_bin_file). The .sbit file itself is the same data behind a
# header and is refused.
param(
    [Parameter(Mandatory = $true)][string]$File,
    [string]$Port = 'COM4',
    # Shift at 100 kHz instead of about 1 MHz, for wiring the fast clock is too much for.
    [switch]$Slow
)

$ErrorActionPreference = 'Stop'

$data = [System.IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $File))
if ($data.Length -ge 16 -and [System.Text.Encoding]::ASCII.GetString($data, 11, 5) -eq 'PANGO') {
    throw "$File is an .sbit file (it starts with the suite's header). Give the .bin file written next to it."
}

# CRC-32 as zlib computes it; the bench program checks every block with it.
$table = New-Object 'uint32[]' 256
for ($n = 0; $n -lt 256; $n++) {
    [uint32]$c = $n
    for ($k = 0; $k -lt 8; $k++) {
        if ($c -band 1) { $c = [uint32]3988292384 -bxor ($c -shr 1) } else { $c = $c -shr 1 }
    }
    $table[$n] = $c
}
function Get-Crc32([byte[]]$Bytes, [int]$Offset, [int]$Count) {
    [uint32]$crc = [uint32]::MaxValue
    for ($i = $Offset; $i -lt $Offset + $Count; $i++) {
        $crc = $table[($crc -bxor $Bytes[$i]) -band 0xFF] -bxor ($crc -shr 8)
    }
    return $crc -bxor [uint32]::MaxValue
}

$serial = New-Object System.IO.Ports.SerialPort $Port, 921600
$serial.DtrEnable = $true
$serial.NewLine = "`n"
$serial.ReadTimeout = 60000
$serial.Open()
try {
    Start-Sleep -Milliseconds 1500
    $serial.DiscardInBuffer()

    function Send-Command([string]$Command) {
        $serial.WriteLine($Command)
        $answer = $serial.ReadLine().Trim()
        Write-Host "$Command -> $answer"
        if (-not $answer.StartsWith('OK')) { throw "The bench program refused: $answer" }
        return $answer
    }

    Send-Command 'ID' | Out-Null
    Send-Command 'JTAG TDI' | Out-Null
    Send-Command 'JTAG STATE' | Out-Null
    $ready = Send-Command ("JTAG LOAD $($data.Length)" + $(if ($Slow) { ' SLOW' } else { '' }))
    if ($ready -notmatch '^OK LOAD READY (\d+)$') { throw "Unexpected answer: $ready" }
    $block = [int]$Matches[1]

    $started = Get-Date
    for ($offset = 0; $offset -lt $data.Length; $offset += $block) {
        $count = [Math]::Min($block, $data.Length - $offset)
        $crc = Get-Crc32 $data $offset $count
        $serial.Write($data, $offset, $count)
        $serial.Write([System.BitConverter]::GetBytes([uint32]$crc), 0, 4)
        $answer = $serial.ReadLine().Trim()
        if ($answer -ne "OK BLOCK $($offset + $count)") { throw "At byte ${offset}: $answer" }
        if (($offset / $block) % 16 -eq 0) {
            Write-Host ("{0,3}% " -f [int](100 * $offset / $data.Length)) -NoNewline
        }
    }
    Write-Host '100%'
    $result = $serial.ReadLine().Trim()
    Write-Host $result
    Write-Host ("Took {0:n0} s." -f ((Get-Date) - $started).TotalSeconds)
    Send-Command 'JTAG STATE' | Out-Null
    if (-not $result.StartsWith('OK')) { exit 1 }
}
finally {
    $serial.Close()
}
