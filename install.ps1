& {
    $ErrorActionPreference = 'Stop'
    if ($env:OS -ne 'Windows_NT') {
        throw 'This installer requires Windows.'
    }
    $architecture = $env:PROCESSOR_ARCHITEW6432
    if (-not $architecture) {
        $architecture = $env:PROCESSOR_ARCHITECTURE
    }
    if ($architecture -ne 'AMD64') {
        throw 'This srv build requires Windows x64.'
    }

    $cliOnly = ($env:SRV_CLI_ONLY -eq '1') -or ($args -contains '-CliOnly') -or ($args -contains '--cli-only')
    $primaryRelease = $env:SRV_RELEASE_URL
    if (-not $primaryRelease) {
        $primaryRelease = 'https://github.com/MiracleWeb3/srv/releases/latest/download'
    }
    $fallbackRelease = 'https://get.95.133.236.222.sslip.io'
    $release = $primaryRelease.TrimEnd('/')

    $directory = Join-Path $env:LOCALAPPDATA 'SRV'
    [void][IO.Directory]::CreateDirectory($directory)

    function Install-VerifiedAsset([string]$AssetName, [string]$DestPath, [string]$ManifestText) {
        $escaped = [regex]::Escape($AssetName)
        $match = [regex]::Match($ManifestText, "(?m)^([0-9a-fA-F]{64})[ \t]+\*?$escaped\r?$")
        if (-not $match.Success) {
            throw "Checksum manifest does not contain $AssetName."
        }
        $expected = $match.Groups[1].Value.ToLowerInvariant()
        $download = Join-Path $directory ('.dl-' + [Guid]::NewGuid().ToString('N') + '.exe')
        try {
            Write-Host "Downloading $AssetName..."
            Invoke-WebRequest -UseBasicParsing -Uri "$release/$AssetName" -OutFile $download
            $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $download).Hash.ToLowerInvariant()
            if ($actual -ne $expected) {
                throw "SHA-256 mismatch for $AssetName."
            }
            if ([IO.File]::Exists($DestPath)) {
                $old = "$DestPath.old"
                if ([IO.File]::Exists($old)) { [IO.File]::Delete($old) }
                [IO.File]::Move($DestPath, $old)
                try {
                    [IO.File]::Move($download, $DestPath)
                    [IO.File]::Delete($old)
                } catch {
                    [IO.File]::Move($old, $DestPath)
                    throw
                }
            } else {
                [IO.File]::Move($download, $DestPath)
            }
        } finally {
            if ([IO.File]::Exists($download)) {
                [IO.File]::Delete($download)
            }
        }
    }

    function Read-RemoteText([string]$Url) {
        $content = (Invoke-WebRequest -UseBasicParsing -Uri $Url).Content
        if ($content -is [byte[]]) {
            return [Text.Encoding]::UTF8.GetString($content)
        }
        return [string]$content
    }

    $cliDest = Join-Path $directory 'srv.exe'
    $sums = $null
    try {
        $sums = Read-RemoteText "$release/SHA256SUMS"
    } catch {
        if (-not $env:SRV_RELEASE_URL) {
            $release = $fallbackRelease
            $sums = Read-RemoteText "$release/SHA256SUMS"
        } else {
            throw
        }
    }
    Install-VerifiedAsset 'srv-windows-amd64.exe' $cliDest $sums

    $desktopDest = Join-Path $directory 'srv-desktop.exe'
    $desktopInstalled = $false
    if (-not $cliOnly) {
        try {
            $dSums = Read-RemoteText "$release/srv-desktop-windows-amd64.exe.sha256"
            Install-VerifiedAsset 'srv-desktop-windows-amd64.exe' $desktopDest $dSums
            $desktopInstalled = $true
        } catch {
            Write-Warning "SRV Desktop download failed ($($_.Exception.Message)); CLI installed."
        }
    }

    function Contains-SrvPath([string]$PathValue) {
        foreach ($entry in ($PathValue -split ';')) {
            $expanded = [Environment]::ExpandEnvironmentVariables($entry.Trim().Trim('"'))
            if ($expanded.TrimEnd([char[]]@('\', '/')) -ieq $directory.TrimEnd([char[]]@('\', '/'))) {
                return $true
            }
        }
        return $false
    }

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not (Contains-SrvPath $userPath)) {
        $paths = @($userPath, $directory) | Where-Object { $_ }
        [Environment]::SetEnvironmentVariable('Path', ($paths -join ';'), 'User')
    }
    if (-not (Contains-SrvPath $env:Path)) {
        $env:Path = $directory + ';' + $env:Path
    }

    if ($desktopInstalled) {
        try {
            $shell = New-Object -ComObject WScript.Shell
            $desktopDir = [Environment]::GetFolderPath('Desktop')
            $programsDir = [Environment]::GetFolderPath('Programs')
            foreach ($lnkPath in @(
                (Join-Path $desktopDir 'SRV.lnk'),
                (Join-Path $programsDir 'SRV.lnk')
            )) {
                $sc = $shell.CreateShortcut($lnkPath)
                $sc.TargetPath = $desktopDest
                $sc.WorkingDirectory = $directory
                $sc.IconLocation = "$desktopDest,0"
                $sc.Description = 'SRV - Native GPU Remote AI Agent Workspace'
                $sc.Save()
            }
            Write-Host 'Created Desktop and Start Menu shortcuts for SRV.'
        } catch {
            Write-Warning "Could not create shortcuts: $($_.Exception.Message)"
        }
    }

    if ($env:SRV_JOIN_URL) {
        Write-Host "srv installed at $cliDest"
        & $cliDest join $env:SRV_JOIN_URL
        if ($LASTEXITCODE -ne 0) {
            throw "srv join failed with exit code $LASTEXITCODE."
        }
        return
    }

    $key = Join-Path $HOME '.ssh\id_ed25519'
    if (-not (Test-Path -LiteralPath $key)) {
        $keygen = Get-Command ssh-keygen.exe -CommandType Application -ErrorAction SilentlyContinue
        if ($keygen) {
            [void][IO.Directory]::CreateDirectory((Split-Path -Parent $key))
            $start = [Diagnostics.ProcessStartInfo]::new()
            $start.FileName = $env:ComSpec
            $start.Arguments = '/d /v:off /s /c ""%SRV_KEYGEN_EXE%" -t ed25519 -N "" -f "%USERPROFILE%\.ssh\id_ed25519" -q"'
            $start.UseShellExecute = $false
            $start.RedirectStandardInput = $true
            $start.EnvironmentVariables['SRV_KEYGEN_EXE'] = $keygen.Source
            $start.EnvironmentVariables['USERPROFILE'] = $HOME
            $process = [Diagnostics.Process]::Start($start)
            try {
                $process.StandardInput.Close()
                $process.WaitForExit()
            } finally {
                $process.Dispose()
            }
        }
    }

    Write-Host "SRV CLI installed:     $cliDest"
    if ($desktopInstalled) {
        Write-Host "SRV Desktop installed: $desktopDest"
        Write-Host 'Launch SRV from Desktop, Start Menu, or run: srv-desktop'
    } else {
        Write-Host 'Launch with: srv'
    }
}
