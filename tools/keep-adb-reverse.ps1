param(
    [string]$Serial = "",
    [int[]]$Ports = @(3389),
    [int]$IntervalSeconds = 2,
    [string]$AdbPath = ""
)

$ErrorActionPreference = "Continue"

function Resolve-Adb {
    param([string]$Explicit)
    if ($Explicit -and (Test-Path -LiteralPath $Explicit)) {
        return (Resolve-Path -LiteralPath $Explicit).Path
    }
    foreach ($root in @($env:ANDROID_HOME, $env:ANDROID_SDK_ROOT, "E:\Android\Sdk")) {
        if ($root) {
            $candidate = Join-Path $root "platform-tools\adb.exe"
            if (Test-Path -LiteralPath $candidate) {
                return $candidate
            }
        }
    }
    $cmd = Get-Command adb -ErrorAction SilentlyContinue
    if ($cmd) {
        return $cmd.Source
    }
    return $null
}

$adb = Resolve-Adb -Explicit $AdbPath
if (-not $adb) {
    Write-Host "[keep-adb-reverse] adb not found. Set ANDROID_HOME or pass -AdbPath."
    exit 1
}

Write-Host ("[keep-adb-reverse] using adb: {0}" -f $adb)
Write-Host ("[keep-adb-reverse] ports: {0}; interval: {1}s" -f (($Ports | ForEach-Object { "tcp:$_" }) -join ", "), $IntervalSeconds)

$lastState = ""
while ($true) {
    try {
        $deviceLines = @(& $adb devices 2>$null | Select-Object -Skip 1)
        $serials = @()
        foreach ($line in $deviceLines) {
            if ($line -match '^(\S+)\s+device(\s|$)') {
                $found = $Matches[1]
                if (-not $Serial -or ($Serial -ieq $found)) {
                    $serials += $found
                }
            }
        }

        $stateParts = @()
        foreach ($serial in $serials) {
            $reverseLines = @(& $adb -s $serial reverse --list 2>$null)
            foreach ($port in $Ports) {
                $present = $false
                foreach ($entry in $reverseLines) {
                    if ($entry -match ("^\S+\s+tcp:{0}\s+tcp:{0}\s*$" -f $port)) {
                        $present = $true
                        break
                    }
                }
                if (-not $present) {
                    $output = & $adb -s $serial reverse ("tcp:{0}" -f $port) ("tcp:{0}" -f $port) 2>&1
                    if ($LASTEXITCODE -eq 0) {
                        $present = $true
                        Write-Host ("[{0}] restored reverse on {1}: tcp:{2} -> tcp:{2}" -f (Get-Date -Format "HH:mm:ss"), $serial, $port)
                    } else {
                        Write-Host ("[{0}] failed to restore reverse on {1} tcp:{2}: {3}" -f (Get-Date -Format "HH:mm:ss"), $serial, $port, ($output -join " "))
                    }
                }
                $stateParts += ("{0}|{1}|{2}" -f $serial, $port, $present)
            }
        }

        if ($stateParts.Count -eq 0) {
            $state = "no-device"
        } else {
            $state = ($stateParts -join ",")
        }
        if ($state -ne $lastState) {
            if ($serials.Count -eq 0) {
                Write-Host ("[{0}] waiting for online adb device..." -f (Get-Date -Format "HH:mm:ss"))
            } else {
                Write-Host ("[{0}] reverse ready on: {1}" -f (Get-Date -Format "HH:mm:ss"), ($serials -join ", "))
            }
            $lastState = $state
        }
    } catch {
        Write-Host ("[{0}] error: {1}" -f (Get-Date -Format "HH:mm:ss"), $_.Exception.Message)
    }
    Start-Sleep -Seconds $IntervalSeconds
}
