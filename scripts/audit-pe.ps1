# Shared PE import and delay-import check. The caller sets the library policy.
function Test-PeImports([string]$Binary) {
    $pe = [Reflection.PortableExecutable.PEReader]::new([IO.File]::OpenRead($Binary))
    try {
        $header = $pe.PEHeaders.PEHeader
        $names = foreach ($mode in 'normal','delay') {
            if ($mode -eq 'normal') { $table = $header.ImportTableDirectory; $offset = 12; $step = 20 }
            else { $table = $header.DelayImportTableDirectory; $offset = 4; $step = 32 }
            if (!$table.Size) { continue }
            [byte[]]$bytes = $pe.GetSectionData($table.RelativeVirtualAddress).GetContent(0,$table.Size)
            for ($i=$offset; $i+4 -le $bytes.Length; $i+=$step) {
                $rva = [BitConverter]::ToInt32($bytes,$i)
                if (!$rva) { break }
                $section = $pe.GetSectionData($rva)
                $dll = [Text.Encoding]::ASCII.GetString([byte[]]$section.GetContent(0,[Math]::Min($section.Length,260))).Split([char]0)[0]
                if ($dll -match $foreignLibrary) { throw "$Binary imports $dll" }
                if ($RequireStaticCrt -and $dll -match '^(?:vcruntime|ucrtbase|msvcrt|api-ms-win-crt-)') { throw "$Binary uses dynamic CRT $dll" }
                $dll
            }
        }
        if (!$names) { throw "No PE imports in $Binary" }
        Write-Host "$Binary  $(($names | Sort-Object -Unique) -join ', ')"
    } finally { $pe.Dispose() }
}
