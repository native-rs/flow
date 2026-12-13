$ErrorActionPreference = 'Stop'
$iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
if (!(Test-Path $iscc)) { choco install innosetup -y --no-progress }
& $iscc setup.iss
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$dir = "$env:RUNNER_TEMP\native Flow проба"
$version = (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
$setup = Get-Item "dist/Flow-Setup-$version-x64.exe"
$sendTo = Join-Path ([Environment]::GetFolderPath('SendTo')) 'Flow.lnk'
$menu = 'HKCU:\Software\Classes\Directory\Background\shell\native.Flow\command'
function Install-Flow {
  $p = Start-Process $setup.FullName -ArgumentList ('/VERYSILENT /NORESTART /DIR="{0}"' -f $dir) -PassThru -Wait
  if ($p.ExitCode -or !(Test-Path "$dir\Flow.exe")) { throw 'installation failed' }
  if (!(Test-Path $sendTo) -or !(Test-Path $menu)) { throw 'Explorer integration not installed' }
  if ((Get-Content "$env:LOCALAPPDATA\native\components\native.flow.path" -Raw) -ne "$dir\Flow.exe") {throw 'registration failed'}
}
Install-Flow
Set-Content "$dir\user.txt" keep
Install-Flow
$env:FLOW_TEST_EXE="$dir\Flow.exe"
function Save-Window($app,$name){
    Add-Type -AssemblyName System.Drawing
    Add-Type @'
    using System.Runtime.InteropServices;
    public class FlowShot {
      [StructLayout(LayoutKind.Sequential)] public struct Box { public int l,t,r,b; }
      [DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr w, out Box rect);
      [DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr w);
      [DllImport("user32.dll")] public static extern bool SystemParametersInfoW(uint action, uint n, ref int value, uint flags);
      [DllImport("user32.dll")] public static extern bool SystemParametersInfoW(uint action, uint n, System.IntPtr value, uint flags);
    }
'@
    $app.Refresh()
    if (!$app.Responding -or !$app.MainWindowHandle -or $app.MainWindowTitle -ne 'native. / Flow'){throw "window not available"}
    [void][FlowShot]::SetForegroundWindow($app.MainWindowHandle)
    Start-Sleep 1
    $rect = New-Object FlowShot+Box
    [void][FlowShot]::GetWindowRect($app.MainWindowHandle,[ref]$rect)
    $im=New-Object Drawing.Bitmap(($rect.r-$rect.l),($rect.b-$rect.t))
    $g=[Drawing.Graphics]::FromImage($im)
    $g.CopyFromScreen($rect.l,$rect.t,0,0,$im.Size)
    $im.Save("$pwd\$name.png",[Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose()
    $im.Dispose()
}
try {
  $env:FLOW_TEST_HOLD='1'
  & ./target/release/examples/verify.exe
  if ($LASTEXITCODE){throw 'integration failed'}
  $app=Get-Process Flow | Where-Object Path -eq $env:FLOW_TEST_EXE | Select-Object -First 1
  if (!$app){throw 'Flow exited'}
  $originalId = $app.Id
  $show = Start-Process -FilePath $env:FLOW_TEST_EXE -ArgumentList '--show-queue' -PassThru
  if (!$show.WaitForExit(9000) -or $show.ExitCode) { throw 'queue activation failed' }
  $instances = @(Get-Process Flow | Where-Object Path -eq $env:FLOW_TEST_EXE)
  if ($instances.Count -ne 1 -or $instances[0].Id -ne $originalId) { throw 'expected the original Flow window' }
  Save-Window $app 'compact-running'
  # Windows Server ships with animation effects off (SPI_GETCLIENTAREAANIMATION); Flow follows
  # that setting, so the clip turns them on the way Windows 11 has them.
  $on = 0
  [void][FlowShot]::SystemParametersInfoW(0x1042, 0, [ref]$on, 0)
  Write-Host "Animation effects were: $on"
  [void][FlowShot]::SystemParametersInfoW(0x1043, 0, [IntPtr]1, 0)
  # Frames of the moving graph, put together into a short clip afterwards.
  New-Item -ItemType Directory -Force frames | Out-Null
  $rect = New-Object FlowShot+Box
  [void][FlowShot]::GetWindowRect($app.MainWindowHandle,[ref]$rect)
  foreach ($n in 0..89) {
    $im=New-Object Drawing.Bitmap(($rect.r-$rect.l),($rect.b-$rect.t))
    $g=[Drawing.Graphics]::FromImage($im)
    $g.CopyFromScreen($rect.l,$rect.t,0,0,$im.Size)
    $im.Save(("$pwd\frames\{0:d3}.png" -f $n),[Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $im.Dispose()
    Start-Sleep -Milliseconds 50
  }
  Start-Sleep 22
  Save-Window $app 'desktop'
} finally {
  Get-Process Flow -ErrorAction SilentlyContinue | Where-Object Path -eq $env:FLOW_TEST_EXE | ForEach-Object {
     [void]$_.CloseMainWindow()
     if (!$_.WaitForExit(9000)){throw "Flow did not close"}
  }
}
$p=Start-Process "$dir\unins000.exe" -ArgumentList '/VERYSILENT /NORESTART' -PassThru -Wait
if ($p.ExitCode -or (Test-Path "$dir\Flow.exe") -or !(Test-Path "$dir\user.txt")) {throw 'uninstall failed'}
if ((Test-Path $sendTo) -or (Test-Path $menu)) { throw 'Explorer integrations remained' }
(Get-FileHash $setup.FullName).Hash | Set-Content dist/SHA256.txt
