#requires -Version 7.2
# The inactive desktop has its own windows and focus. Never switch desktops
# or fall back to an interactive run when desktop creation fails.
param(
    [ValidateSet('Suite','Screens','Preview','Recovery','Tray','WebViews')]
    [string] $Mode = 'Suite',
    [ValidatePattern('^DockTest[0-9a-f]{32}$')]
    [string] $Desktop
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw '需要 Windows 桌面环境' }
$root = Split-Path $PSScriptRoot -Parent
if (!('DockTestDesktop' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
using System.ComponentModel;

public static class DockTestDesktop {
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
    struct Startup {
        public int cb;
        public string reserved, desktop, title;
        public int x,y,cx,cy,cols,rows,fill,flags;
        public short show, reservedSize;
        public IntPtr reservedData, input, output, error;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Info { public IntPtr process, thread; public int pid, tid; }
    [DllImport("user32", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, uint flags, uint access, IntPtr security);
    [DllImport("user32")] static extern bool CloseDesktop(IntPtr desktop);
    [DllImport("user32")] static extern IntPtr GetThreadDesktop(uint id);
    [DllImport("kernel32")] static extern uint GetCurrentThreadId();
    [DllImport("user32", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern bool GetUserObjectInformation(IntPtr h, int what, StringBuilder buf, int bytes, out int size);
    [DllImport("kernel32", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern bool CreateProcess(string path, StringBuilder args, IntPtr p, IntPtr t, bool inherit,
        uint flags, IntPtr env, string cwd, ref Startup startup, out Info info);
    [DllImport("kernel32", SetLastError=true)] static extern uint WaitForSingleObject(IntPtr h, uint ms);
    [DllImport("kernel32", SetLastError=true)] static extern bool GetExitCodeProcess(IntPtr p, out int code);
    [DllImport("kernel32")] static extern bool CloseHandle(IntPtr h);
    public static string Current() {
        var name = new StringBuilder(256);
        int size;
        if (!GetUserObjectInformation(GetThreadDesktop(GetCurrentThreadId()), 2, name, 512, out size))
            throw new Win32Exception();
        return name.ToString();
    }
    public static int Run(string desktop, string path, string args, string cwd) {
        var h = CreateDesktop(desktop, IntPtr.Zero, IntPtr.Zero, 0, 0x000000cf, IntPtr.Zero);
        if (h == IntPtr.Zero) throw new Win32Exception();
        try {
            var startup = new Startup { cb = Marshal.SizeOf<Startup>(), desktop = desktop };
            Info info;
            if (!CreateProcess(path, new StringBuilder(args), IntPtr.Zero, IntPtr.Zero, false,
                0x08000000, IntPtr.Zero, cwd, ref startup, out info)) throw new Win32Exception();
            try {
                int result;
                if (WaitForSingleObject(info.process, uint.MaxValue) != 0 ||
                    !GetExitCodeProcess(info.process, out result)) throw new Win32Exception();
                return result;
            } finally { CloseHandle(info.thread); CloseHandle(info.process); }
        } finally { CloseDesktop(h); }
    }
}
'@
}
if (!$Desktop) {
    $name = 'DockTest' + [guid]::NewGuid().ToString('N')
    $log = Join-Path ([IO.Path]::GetTempPath()) "$name.log"
    $pwsh = Join-Path $PSHOME 'pwsh.exe'
    $cmd = '"{0}" -NoProfile -NonInteractive -File "{1}" -Mode {2} -Desktop {3}' -f $pwsh,$PSCommandPath,$Mode,$name
    $code = [DockTestDesktop]::Run($name, $pwsh, $cmd, $root)
    if (!(Test-Path -LiteralPath $log -PathType Leaf)) { throw "后台桌面未产生测试记录，退出码 $code" }
    Get-Content -LiteralPath $log
    Remove-Item -LiteralPath $log
    exit $code
}
if ([DockTestDesktop]::Current() -cne $Desktop) { throw '未处于独立测试桌面，停止执行' }
$log = Join-Path ([IO.Path]::GetTempPath()) "$Desktop.log"
Set-Location -LiteralPath $root
$OutputEncoding = [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$env:RUST_TEST_THREADS = '1'
$env:CODEXDOCK_HEADLESS = '1'
$env:CODEXDOCK_TEST_IMAGES = $null
try {
    & {
        "Independent desktop verified / $Mode"
        if ($Mode -eq 'Suite') {
            & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -NonInteractive -Command '[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); & .\test.ps1'
        } else {
            [string[]]$cases = switch ($Mode) {
                'Screens' {
                    $env:CODEXDOCK_TEST_IMAGES = (New-Item -ItemType Directory -Force -Path target\ui-headless\raw).FullName
                    $env:CODEXDOCK_TEST_SCALES = '1'
                    'tests::native_window_and_controls'
                    'tests::review::review_workbench'
                    'taskbar::quota::flyout::tests::renders_to_native_strip_and_maps_rows_to_original_thread_even_in_all_view'
                }
                'WebViews' {
                    'preview::renderer::tests::pelican_preview_renders_isolated_html_and_replays_svg'
                    'auth::browser::tests::isolated_webview_and_callback'
                    'auth::browser::tests::webview_sends_https_to_login_proxy'
                }
                'Preview' { 'tests::review::review_isolated_executable' }
                'Recovery' { 'app::qa::automatic_switch_resumes_once_with_the_verified_account' }
                'Tray' { 'app::qa::tray_keeps_quota_timer_until_explicit_exit' }
            }
            if (!$cases.Count) { throw '未选择测试' }
            .\dev.ps1 test --locked --bin codexdock '--' --exact @cases --include-ignored --nocapture --test-threads=1
        }
    } *>&1 | Out-File -LiteralPath $log -Encoding utf8
    $result = $LASTEXITCODE
    if ($result -eq 0 -and $Mode -ne 'Suite') {
        $passed = (Select-String -LiteralPath $log -Pattern '^test .* \.\.\. ok$').Count
        $expected = if ($Mode -in 'Screens','WebViews') { 3 } else { 1 }
        if ($passed -ne $expected) { throw "缺少测试结果，预期 $expected，得到 $passed" }
    }
    exit $result
} catch {
    $_ | Out-String | Add-Content -LiteralPath $log
    exit 1
}
