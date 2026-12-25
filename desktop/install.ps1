# Installs the desktop app on Windows, or updates the one that is there:
#
#   irm https://raw.githubusercontent.com/two-net/twominal-lounge/main/desktop/install.ps1 | iex
#
# Microsoft does not know who has made this app. For a setup that a browser has
# downloaded, Windows would warn the user first.
#
# install.sh is the same for macOS.

# If the download of this script breaks off, nothing happens, because the call at
# the end is missing.
function Install-TwominalLounge {
    $ErrorActionPreference = 'Stop'
    # Windows PowerShell takes many times as long if it shows the progress.
    $ProgressPreference = 'SilentlyContinue'
    $release = 'https://github.com/two-net/twominal-lounge/releases/latest/download'

    # Older ones cannot leave the cursors and lines on a share out of the picture.
    $system = [Environment]::OSVersion.Version
    if ($system -lt [Version]'10.0.19041') {
        throw "Twominal Lounge needs Windows 10, version 2004, or later, and this is $system"
    }

    $setup = Join-Path ([IO.Path]::GetTempPath()) "twominal-lounge-$([Guid]::NewGuid()).exe"
    try {
        Write-Host 'Downloading Twominal Lounge'
        $file = 'twominal-lounge-windows-x64-setup.exe'
        Invoke-WebRequest "$release/$file" -OutFile $setup -UseBasicParsing
        # Only shows its progress, and then opens the app. `Start-Process -Wait` would also wait
        # until the user quits the app.
        $process = [Diagnostics.Process]::Start($setup, '/P /R')
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) {
            throw "The setup has failed with code $($process.ExitCode)"
        }
        Write-Host 'Twominal Lounge is installed'
    } finally {
        Remove-Item $setup -ErrorAction SilentlyContinue
    }
}

Install-TwominalLounge
