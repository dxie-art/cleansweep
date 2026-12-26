# Opens the program on Windows and uses it with the mouse, by the names a screen reader would read.
# With -Forbidden, the Recycle Bin does not work, and the program must say so and move nothing.
param([switch]$Forbidden)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type 'using System; using System.Runtime.InteropServices; public class M { [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y); [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool r); }'
function Picture($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size); $i.Save("$env:TEMP\w.jpg", "Jpeg")
  Write-Host "PICTURE $name"; ([Convert]::ToBase64String([IO.File]::ReadAllBytes("$env:TEMP\w.jpg")) -split '(.{160})' | Where-Object { $_ }) -join "`n" | Write-Host; Write-Host "END $name"
}
function Press($name, [switch]$lowest) {
  $all = $script:window.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -like $name }
  if (-not $all) { Write-Host "no $name"; return }
  $e = $all | Sort-Object { $_.Current.BoundingRectangle.Y } -Descending:$lowest | Select-Object -First 1
  $r = $e.Current.BoundingRectangle; $x = [int]($r.X + $r.Width / 2); $y = [int]($r.Y + $r.Height / 2)
  Write-Host "pressing $($e.Current.Name) at $x,$y"
  [M]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -Milliseconds 200; [M]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [M]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 1400
}
function Print($dir) { $h = Get-ChildItem -Recurse -File -Force $dir | Where-Object FullName -NotLike '*\.git\*' | Sort-Object FullName | ForEach-Object { (Get-FileHash $_.FullName).Hash + $_.FullName }; $s = [IO.MemoryStream]::new([Text.Encoding]::UTF8.GetBytes($h -join "`n")); (Get-FileHash -InputStream $s).Hash.Substring(0, 12) }
$code = "$env:USERPROFILE\code"; $program = "$env:USERPROFILE\AppData\Local\Programs\Chat\resources\app"
foreach ($p in "old", "new") {
  New-Item -Force -ItemType Directory "$code\$p\target\debug\deps" | Out-Null; '[package]' > "$code\$p\Cargo.toml"; 'target' | Out-File -Encoding ascii "$code\$p\.gitignore"
  [IO.File]::WriteAllBytes("$code\$p\target\debug\deps\liba.rlib", [byte[]]::new(20000000))
  git -C "$code\$p" init -q; git -C "$code\$p" add .; git -C "$code\$p" -c user.name=T -c user.email=t@example.invalid commit -qm x
}
Get-ChildItem -Recurse -File "$code\old" | ForEach-Object { $_.LastWriteTime = '2026-01-01' }
New-Item -Force -ItemType Directory "$program\node_modules\a" | Out-Null; '{}' > "$program\package.json"; 'x' > "$program\node_modules\a\i.js"
$before = (Print $code), (Print $program)
$p = Start-Process -PassThru target\release\cleansweep.exe; Start-Sleep 6
if ($p.HasExited) { Write-Host "RESULT the window did not open"; Picture nowindow; exit 1 }
$script:window = [System.Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle); [M]::MoveWindow($p.MainWindowHandle, 20, 10, 980, 700, $true) | Out-Null; [M]::SetForegroundWindow($p.MainWindowHandle) | Out-Null; Start-Sleep 1
Picture first_run; Press "~*code"; Start-Sleep 5; Picture found
Write-Host "== as a screen reader reads it"; $window.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { Write-Host "  $($_.Current.ControlType.ProgrammaticName -replace 'ControlType.') $($_.Current.Name)" }
Press "Move to Recycle Bin"; Start-Sleep 2; Picture $(if ($Forbidden) { "forbidden" } else { "confirm" })
$said = $window.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -like "*MB. *" } | ForEach-Object { $_.Current.Name } | Select-Object -Last 1
Write-Host "RESULT it says: $said"
Press "Move to Recycle Bin" -lowest; Start-Sleep 2; Picture moved
Write-Host "RESULT moved: old has [$(Get-ChildItem "$code\old" -Name)]"; $gone = -not (Test-Path "$code\old\target")
Press "Put back"; Start-Sleep 2; Picture back
$after = (Print $code), (Print $program)
Write-Host "RESULT put back: old has [$(Get-ChildItem "$code\old" -Name)], every file $(if ($before[0] -eq $after[0]) { 'the same' } else { 'DIFFERENT' }), the installed program $(if ($before[1] -eq $after[1]) { 'untouched' } else { 'CHANGED' })"
Stop-Process $p
if ("$before" -ne "$after") { exit 1 }
if ($Forbidden -and ($gone -or $said -notlike "*does not work here*")) { Write-Host "RESULT it should have said that it cannot"; exit 1 }
if (-not $Forbidden -and (-not $gone -or $said -notlike "*You can put everything back*")) { Write-Host "RESULT it should have moved it"; exit 1 }
# Not the exit code of whatever ran last.
exit 0
