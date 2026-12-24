param([string]$jsfl,[string]$out,[int]$wait=60)
Add-Type @"
using System;using System.Text;using System.Runtime.InteropServices;
public class W{public delegate bool P(IntPtr h,IntPtr l);
[DllImport("user32.dll")]public static extern bool EnumWindows(P p,IntPtr l);
[DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
[DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
[DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);}
"@
Remove-Item $out -ErrorAction SilentlyContinue
$a=(Get-Process Animate).Id
Start-Process "C:\Program Files\Adobe\Adobe Animate 2023\Animate.exe" -ArgumentList "`"$jsfl`"" -WindowStyle Minimized
$t=Get-Date; $seen=@{}
while(((Get-Date)-$t).TotalSeconds -lt $wait -and -not (Test-Path $out)){
 $ids=(Get-Process Animate -ErrorAction SilentlyContinue).Id
 [W]::EnumWindows({param($h,$l) $p=0;[void][W]::GetWindowThreadProcessId($h,[ref]$p); if($ids -contains $p -and [W]::IsWindowVisible($h)){$s=New-Object Text.StringBuilder 300;[void][W]::GetWindowText($h,$s,300);$n=$s.ToString(); if($n -and -not $seen[$n]){$seen[$n]=1;Write-Host "window: $n"}; if($n -like "*JSFL*" -or $n -eq "Adobe Animate"){[void][W]::PostMessage($h,0x100,[IntPtr]13,[IntPtr]0);[void][W]::PostMessage($h,0x101,[IntPtr]13,[IntPtr]0)}}; return $true},[IntPtr]::Zero)|Out-Null
 Start-Sleep -Milliseconds 500}
if(Test-Path $out){"done in $([int]((Get-Date)-$t).TotalSeconds)s"}else{"no output"}
