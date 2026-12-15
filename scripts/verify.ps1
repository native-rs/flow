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
Add-Type -AssemblyName System.Drawing
Add-Type @'
    using System.Runtime.InteropServices;
    public class FlowShot {
      [StructLayout(LayoutKind.Sequential)] public struct Box { public int l,t,r,b; }
      [DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr w, out Box rect);
      [DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr w);
      [DllImport("user32.dll")] public static extern bool GetClientRect(System.IntPtr w, out Box rect);
      [DllImport("user32.dll")] public static extern uint GetDpiForWindow(System.IntPtr w);
      [DllImport("user32.dll")] public static extern bool IsIconic(System.IntPtr w);
      [DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr w, int cmd);
      [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
      [DllImport("user32.dll")] public static extern bool ClientToScreen(System.IntPtr w, ref Point p);
      [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, System.UIntPtr extra);
      [StructLayout(LayoutKind.Sequential)] public struct Point { public int x,y; }
    }
'@
function Save-Window($app,$name){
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

function Wait-Until($check, [string]$why, [int]$seconds = 10) {
  $end = [DateTime]::UtcNow.AddSeconds($seconds)
  do {
    if (& $check) { return }
    Start-Sleep -Milliseconds 100
  } while ([DateTime]::UtcNow -lt $end)
  throw "Timed out: $why"
}
function Get-FlowWindow {
  return Get-Process Flow -ErrorAction SilentlyContinue |
    Where-Object Path -eq $env:FLOW_TEST_EXE | Select-Object -First 1
}
function Client-Height ($app) {
  $rect = New-Object FlowShot+Box
  $app.Refresh()
  if (!$app.MainWindowHandle -or ![FlowShot]::GetClientRect($app.MainWindowHandle,[ref]$rect)) { return 0 }
  $dpi = [FlowShot]::GetDpiForWindow($app.MainWindowHandle)
  if (!$dpi) { return 0 }
  return ($rect.b - $rect.t) * 96.0 / $dpi
}
function Wait-Layout ($app, [int]$target, [string]$step = "window layout") {
  Wait-Until { [math]::Abs((Client-Height $app) - $target) -le 15 } "$step; expected height $target"
}
function Click-InWindow ($app, [double]$x, [double]$y) {
  $app.Refresh()
  $hwnd = $app.MainWindowHandle
  if (!$hwnd) { throw 'No Flow window to click' }
  [void][FlowShot]::SetForegroundWindow($hwnd)
  $dpi = [FlowShot]::GetDpiForWindow($hwnd)
  $pt = New-Object FlowShot+Point
  $pt.x = [int]($x * $dpi / 96.0)
  $pt.y = [int]($y * $dpi / 96.0)
  if (![FlowShot]::ClientToScreen($hwnd,[ref]$pt)) { throw 'Cannot find Flow button' }
  [void][FlowShot]::SetCursorPos($pt.x,$pt.y)
  [FlowShot]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
  [FlowShot]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
}
function Read-Progress {
  try { return Get-Content -LiteralPath $hold.status -Raw | ConvertFrom-Json }
  catch { return $null }
}
function Wait-State ([string]$state) {
  Wait-Until { (Read-Progress).state -eq $state } "transfer state $state (was $((Read-Progress).state))"
}
try {
  $env:FLOW_TEST_HOLD = "$env:RUNNER_TEMP/flow-ui-job.json"
  & ./target/release/examples/verify.exe
  if ($LASTEXITCODE) { throw 'integration failed' }
  $hold = Get-Content -LiteralPath $env:FLOW_TEST_HOLD -Raw | ConvertFrom-Json
  Remove-Item Env:\FLOW_TEST_HOLD
  $app = Get-FlowWindow
  if (!$app) { throw 'Flow exited' }
  $originalId = $app.Id

  Wait-Layout $app 228
  Wait-State 'running'
  Save-Window $app 'compact-running'
  Click-InWindow $app 70 206
  Wait-Layout $app 328
  New-Item -ItemType Directory -Force frames | Out-Null
  Save-Window $app 'frames/001-details'

  # X in the transfer header asks before cancelling. Back keeps the same copy alive.
  Click-InWindow $app 511 78
  Wait-Layout $app 248
  Wait-State 'running'
  Click-InWindow $app 357 215
  Wait-Layout $app 328

  Click-InWindow $app 469 78
  Wait-State 'paused'
  $pausedBytes = (Read-Progress).bytes
  Start-Sleep -Milliseconds 600
  if ((Read-Progress).bytes -ne $pausedBytes) { throw 'bytes changed while paused' }
  Save-Window $app 'frames/002-paused'
  Click-InWindow $app 469 78
  Wait-State 'running'

  # Minimize keeps the transfer alive, while closing preserves a resumable partial result.
  [void][FlowShot]::ShowWindow($app.MainWindowHandle,6)
  Wait-Until { [FlowShot]::IsIconic($app.MainWindowHandle) } 'minimize'
  $before = (Read-Progress).bytes
  Wait-Until { (Read-Progress).bytes -gt $before } 'progress while minimized'
  [void][FlowShot]::ShowWindow($app.MainWindowHandle,9)
  Wait-Layout $app 328
  if ((!$app.CloseMainWindow()) -or (!$app.WaitForExit(9000))) { throw 'Flow did not close' }
  Wait-State 'paused'

  # Cold activation opens the queue; a second activation brings back that same process and queue.
  $app = Start-Process -FilePath $env:FLOW_TEST_EXE -ArgumentList '--show-queue' -PassThru
  Wait-Layout $app 546 'cold --show-queue'
  Save-Window $app 'frames/003-queue-cold'
  Click-InWindow $app 521 61
  Wait-Layout $app 228
  $show = Start-Process -FilePath $env:FLOW_TEST_EXE -ArgumentList '--show-queue' -PassThru
  if (!$show.WaitForExit(9000) -or $show.ExitCode) { throw 'queue activation failed' }
  $instances = @(Get-Process Flow | Where-Object Path -eq $env:FLOW_TEST_EXE)
  if ($instances.Count -ne 1 -or $instances[0].Id -ne $app.Id -or $app.Id -eq $originalId) { throw 'expected a single restarted Flow window' }
  Wait-Layout $app 546 'warm --show-queue'
  Save-Window $app 'frames/004-queue-warm'
  Click-InWindow $app 521 61
  Wait-Layout $app 228
  Click-InWindow $app 469 78
  Wait-State 'running'
  $env:FLOW_TEST_VERIFY_HOLD = "$env:RUNNER_TEMP/flow-ui-job.json"
  & ./target/release/examples/verify.exe
  if ($LASTEXITCODE) { throw 'the resumed copy did not match the source' }
  Remove-Item Env:\FLOW_TEST_VERIFY_HOLD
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
