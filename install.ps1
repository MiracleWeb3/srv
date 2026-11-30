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

    $release = 'https://get.95.133.236.222.sslip.io'
    $asset = 'srv-windows-amd64.exe'
    $directory = Join-Path $env:LOCALAPPDATA 'srv'
    $destination = Join-Path $directory 'srv.exe'
    $download = Join-Path $directory ('.srv-' + [Guid]::NewGuid().ToString('N') + '.exe')
    [void][IO.Directory]::CreateDirectory($directory)

    Write-Host "Downloading $asset..."
    try {
        $sums = (Invoke-WebRequest -UseBasicParsing -Uri "$release/SHA256SUMS").Content
        if ($sums -is [byte[]]) {
            $sums = [Text.Encoding]::UTF8.GetString($sums)
        }
        $match = [regex]::Match($sums, '(?m)^([0-9a-fA-F]{64})[ \t]+\*?srv-windows-amd64\.exe\r?$')
        if (-not $match.Success) {
            throw 'SHA256SUMS does not contain the Windows package.'
        }
        Invoke-WebRequest -UseBasicParsing -Uri "$release/$asset" -OutFile $download
        if ((Get-FileHash -Algorithm SHA256 -LiteralPath $download).Hash -ne $match.Groups[1].Value) {
            throw 'The downloaded srv.exe did not match SHA256SUMS.'
        }
        if ([IO.File]::Exists($destination)) {
            [IO.File]::Replace($download, $destination, [NullString]::Value)
        } else {
            [IO.File]::Move($download, $destination)
        }
    } finally {
        if ([IO.File]::Exists($download)) {
            [IO.File]::Delete($download)
        }
    }

    function Contains-SrvPath([string]$PathValue) {
        foreach ($entry in ($PathValue -split ';')) {
            $expanded = [Environment]::ExpandEnvironmentVariables($entry.Trim().Trim('"'))
            if ($expanded.TrimEnd([char[]]@('\', '/')) -eq $directory.TrimEnd([char[]]@('\', '/'))) {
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

    if ($env:SRV_JOIN_URL) {
        Write-Host "srv installed at $destination"
        & $destination join $env:SRV_JOIN_URL
        if ($LASTEXITCODE -ne 0) {
            throw "srv join failed with exit code $LASTEXITCODE."
        }
        $completion = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('0JPQvtGC0L7QstC+ISDQl9Cw0L/Rg9GB0YLQuNGC0LU6IHNydg=='))
        Write-Host $completion
        return
    }

    $key = Join-Path $HOME '.ssh\id_ed25519'
    if (-not (Test-Path -LiteralPath $key)) {
        $keygen = Get-Command ssh-keygen.exe -CommandType Application -ErrorAction SilentlyContinue
        if ($keygen) {
            [void][IO.Directory]::CreateDirectory((Split-Path -Parent $key))
            $start = [Diagnostics.ProcessStartInfo]::new()
            $start.FileName = $env:ComSpec
            # Pass the command line intact so Windows PowerShell preserves -N "".
            $start.Arguments = '/d /v:off /s /c ""%SRV_KEYGEN_EXE%" -t ed25519 -N "" -f "%USERPROFILE%\.ssh\id_ed25519" -q"'
            $start.UseShellExecute = $false
            $start.RedirectStandardInput = $true
            $start.EnvironmentVariables['SRV_KEYGEN_EXE'] = $keygen.Source
            $start.EnvironmentVariables['USERPROFILE'] = $HOME
            $process = [Diagnostics.Process]::Start($start)
            try {
                $process.StandardInput.Close()
                $process.WaitForExit()
                if ($process.ExitCode -ne 0) {
                    Write-Warning "ssh-keygen exited with code $($process.ExitCode)."
                }
            } finally {
                $process.Dispose()
            }
        } else {
            Write-Host 'Install the Windows OpenSSH Client to use SSH and ssh-keygen.'
        }
    }

    Write-Host "srv installed at $destination"
    if ($env:SRV_DESKTOP -eq '1' -or $args -contains '-Desktop' -or $args -contains '--desktop') {
        $desktopDest = Join-Path $directory 'SRV-Desktop-Setup.exe'
        try {
            Invoke-WebRequest -UseBasicParsing -Uri "$release/SRV_0.1.0_x64-setup.exe" -OutFile $desktopDest
            Write-Host "SRV Desktop installer downloaded to $desktopDest"
        } catch {
            Write-Host 'SRV Desktop installer not yet published; launch the local control plane anytime with: srv panel'
        }
    }
    & $destination doctor
    if ($LASTEXITCODE -ne 0) {
        Write-Warning 'srv doctor reported a configuration issue.'
    }
    if ((Test-Path -LiteralPath $key -PathType Leaf) -and (Test-Path -LiteralPath "$key.pub" -PathType Leaf)) {
        Write-Host ((Get-Content -LiteralPath "$key.pub" -Raw -Encoding UTF8).TrimEnd())
    } elseif (Test-Path -LiteralPath $key -PathType Leaf) {
        Write-Warning "Public key file is missing: $key.pub"
    }
    # Keep the source ASCII for Windows PowerShell's HTTP text decoder.
    $completion = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('0JPQvtGC0L7QstC+ISDQl9Cw0L/Rg9GB0YLQuNGC0LU6IHNydg=='))
    Write-Host $completion
}
