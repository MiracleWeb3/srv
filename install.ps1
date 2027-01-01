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
    $arcadeOnly = ($args -contains '--arcade') -or ($args -contains '-Arcade')
    $installMode = 'ask'
    if ($cliOnly) { $installMode = 'cli' }
    elseif (($args -contains '--desktop') -or ($args -contains '-Desktop')) { $installMode = 'both' }
    elseif (($args -contains '--desktop-only') -or ($args -contains '-DesktopOnly')) { $installMode = 'desktop' }

    $primaryRelease = $env:SRV_RELEASE_URL
    if (-not $primaryRelease) {
        $primaryRelease = 'https://github.com/MiracleWeb3/srv/releases/latest/download'
    }
    $fallbackRelease = 'https://get.95.133.236.222.sslip.io'
    $release = $primaryRelease.TrimEnd('/')

    $directory = Join-Path $env:LOCALAPPDATA 'SRV'
    [void][IO.Directory]::CreateDirectory($directory)
    $cacheDir = Join-Path $directory 'cache'
    [void][IO.Directory]::CreateDirectory($cacheDir)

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
    $desktopDest = Join-Path $directory 'srv-desktop.exe'
    $cliInstalled = $false
    $desktopInstalled = $false
    $launchDesktop = $false
    $restartOldDesktop = $false
    $runningPids = ''
    $receiptShown = $false
    $usedNative = $false

    $isInteractive = ($env:SRV_PLAIN -ne '1') -and ($env:SRV_NONINTERACTIVE -ne '1') -and [Environment]::UserInteractive -and (-not [Console]::IsOutputRedirected) -and (-not [Console]::IsInputRedirected)
    $hasCurl = [bool](Get-Command curl.exe -CommandType Application -ErrorAction SilentlyContinue)

    if (($isInteractive -or $arcadeOnly) -and $hasCurl) {
        $instAsset = 'srv-installer-windows-amd64.exe'
        $nativeBin = $null
        if ($env:SRV_INSTALLER_BIN -and (Test-Path -LiteralPath $env:SRV_INSTALLER_BIN)) {
            $nativeBin = $env:SRV_INSTALLER_BIN
        } else {
            $bases = if ($env:SRV_RELEASE_URL) { @($release) } else { @($release, $fallbackRelease) }
            foreach ($b in $bases) {
                try {
                    Write-Host -NoNewline "`r◈ Подключение к SRV Installer...   "
                    $sumTxt = Read-RemoteText "$b/$instAsset.sha256"
                    $m = [regex]::Match($sumTxt, "(?m)^([0-9a-fA-F]{64})[ \t]+\*?$([regex]::Escape($instAsset))\r?$")
                    if (-not $m.Success) { continue }
                    $exp = $m.Groups[1].Value.ToLowerInvariant()
                    $short = $exp.Substring(0, 12)
                    $cached = Join-Path $cacheDir "srv-installer-windows-amd64-$short.exe"
                    if (Test-Path -LiteralPath $cached) {
                        $have = (Get-FileHash -Algorithm SHA256 -LiteralPath $cached).Hash.ToLowerInvariant()
                        if ($have -eq $exp) {
                            $nativeBin = $cached
                            break
                        }
                    }
                    Write-Host -NoNewline "`r◈ Загрузка SRV Installer + 37 игр...   "
                    $tmpInst = Join-Path $cacheDir ('.inst-' + [Guid]::NewGuid().ToString('N') + '.exe')
                    try {
                        Invoke-WebRequest -UseBasicParsing -Uri "$b/$instAsset" -OutFile $tmpInst
                        $act = (Get-FileHash -Algorithm SHA256 -LiteralPath $tmpInst).Hash.ToLowerInvariant()
                        if ($act -eq $exp) {
                            if (Test-Path -LiteralPath $cached) { [IO.File]::Delete($cached) }
                            [IO.File]::Move($tmpInst, $cached)
                            $nativeBin = $cached
                            break
                        }
                    } finally {
                        if (Test-Path -LiteralPath $tmpInst) { [IO.File]::Delete($tmpInst) }
                    }
                } catch {
                    continue
                }
            }
            Write-Host -NoNewline "`r                                              `r"
        }

        if ($nativeBin) {
            if ($arcadeOnly) {
                & $nativeBin --arcade
                return
            }
            $stateFile = Join-Path ([IO.Path]::GetTempPath()) ('.srv-install-state-' + [Guid]::NewGuid().ToString('N'))
            $prevEnv = @{}
            $setVars = @{
                SRV_PRIMARY       = $release
                SRV_FALLBACK      = $fallbackRelease
                SRV_EXPLICIT      = $(if ($env:SRV_RELEASE_URL) { '1' } else { '' })
                SRV_INSTALL_MODE  = $installMode
                SRV_BIN           = $directory
                SRV_CLI_ASSET     = 'srv-windows-amd64.exe'
                SRV_DESKTOP_ASSET = 'srv-desktop-windows-amd64.exe'
                SRV_OS            = 'windows'
                SRV_STATE_FILE    = $stateFile
            }
            foreach ($k in $setVars.Keys) {
                $prevEnv[$k] = [Environment]::GetEnvironmentVariable($k, 'Process')
                [Environment]::SetEnvironmentVariable($k, $setVars[$k], 'Process')
            }
            try {
                & $nativeBin
                $instCode = $LASTEXITCODE
            } finally {
                foreach ($k in $prevEnv.Keys) {
                    [Environment]::SetEnvironmentVariable($k, $prevEnv[$k], 'Process')
                }
            }
            if ($instCode -eq 130) {
                if (Test-Path -LiteralPath $stateFile) { [IO.File]::Delete($stateFile) }
                return
            }
            if ($instCode -eq 0 -and (Test-Path -LiteralPath $stateFile)) {
                foreach ($line in (Get-Content -LiteralPath $stateFile)) {
                    $idx = $line.IndexOf('=')
                    if ($idx -gt 0) {
                        $k = $line.Substring(0, $idx).Trim()
                        $v = $line.Substring($idx + 1).Trim()
                        switch ($k) {
                            'cli_installed'       { $cliInstalled = ($v -eq 'true') }
                            'desktop_installed'   { $desktopInstalled = ($v -eq 'true') }
                            'launch_desktop'      { $launchDesktop = ($v -eq 'true') }
                            'restart_old_desktop' { $restartOldDesktop = ($v -eq 'true') }
                            'running_pids'        { $runningPids = $v }
                            'receipt_shown'       { $receiptShown = ($v -eq 'true') }
                        }
                    }
                }
                [IO.File]::Delete($stateFile)
                $usedNative = $true
            } elseif (Test-Path -LiteralPath $stateFile) {
                [IO.File]::Delete($stateFile)
            }
        }
    }

    if (-not $usedNative) {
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
        $cliInstalled = $true

        if (-not $cliOnly) {
            try {
                $dSums = Read-RemoteText "$release/srv-desktop-windows-amd64.exe.sha256"
                Install-VerifiedAsset 'srv-desktop-windows-amd64.exe' $desktopDest $dSums
                $desktopInstalled = $true
            } catch {
                Write-Warning "SRV Desktop download failed ($($_.Exception.Message)); CLI installed."
            }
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
        try {
            $protoKey = 'HKCU:\Software\Classes\srv'
            $iconKey  = "$protoKey\DefaultIcon"
            $cmdKey   = "$protoKey\shell\open\command"
            New-Item -Path $protoKey -Force | Out-Null
            Set-ItemProperty -Path $protoKey -Name '(Default)' -Value 'URL:SRV Workspace Invite'
            New-ItemProperty -Path $protoKey -Name 'URL Protocol' -Value '' -PropertyType String -Force | Out-Null
            New-Item -Path $iconKey -Force | Out-Null
            Set-ItemProperty -Path $iconKey -Name '(Default)' -Value "`"$desktopDest`",0"
            New-Item -Path $cmdKey -Force | Out-Null
            Set-ItemProperty -Path $cmdKey -Name '(Default)' -Value "`"$desktopDest`" `"%1`""
        } catch {
            Write-Warning "Could not register srv:// protocol handler: $($_.Exception.Message)"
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

    if (-not $receiptShown) {
        Write-Host "SRV CLI installed:     $cliDest"
        if ($desktopInstalled) {
            Write-Host "SRV Desktop installed: $desktopDest"
            Write-Host 'Launch SRV from Desktop, Start Menu, or run: srv-desktop'
        } else {
            Write-Host 'Launch with: srv'
        }
    }

    if ($launchDesktop -and $desktopInstalled -and (Test-Path -LiteralPath $desktopDest)) {
        if ($restartOldDesktop -and $runningPids) {
            $kills = @()
            foreach ($tok in ($runningPids -split '\s+')) {
                if ($tok -match '^\d+$') { $kills += "taskkill /PID $tok /F >nul 2>&1" }
            }
            if ($kills.Count -gt 0) {
                $safeBin = $desktopDest.Replace('"', '')
                $cmdStr = "ping -n 2 127.0.0.1 >nul & $($kills -join ' & ') & ping -n 2 127.0.0.1 >nul & start `"`" `"$safeBin`""
                Start-Process -FilePath 'cmd.exe' -ArgumentList '/d','/c',$cmdStr -WindowStyle Hidden
            } else {
                Start-Process -FilePath $desktopDest
            }
        } else {
            Start-Process -FilePath $desktopDest
        }
    }
}
