param([int] $ProcessId, [string] $Title)
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class VeraTestWindow
{
    private delegate bool WindowVisitor(IntPtr window, IntPtr state);
    [StructLayout(LayoutKind.Sequential)]
    private struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] private static extern bool EnumWindows(WindowVisitor visitor, IntPtr state);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out int owner);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowText(IntPtr window, StringBuilder text, int length);
    [DllImport("user32.dll")] private static extern bool GetClientRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] private static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] private static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);

    public static object Find(int processId, string title)
    {
        SetThreadDpiAwarenessContext(new IntPtr(-4));
        object result = null;
        EnumWindows((window, state) =>
        {
            int owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner != processId) return true;
            var caption = new StringBuilder(title.Length + 2);
            GetWindowText(window, caption, caption.Capacity);
            if (caption.ToString() != title) return true;
            Rect rect, outer;
            if (GetClientRect(window, out rect) && GetWindowRect(window, out outer))
                result = new { x = outer.Left, y = outer.Top, width = rect.Right - rect.Left, height = rect.Bottom - rect.Top,
                    dpi = GetDpiForWindow(window), visible = IsWindowVisible(window), minimized = IsIconic(window) };
            return false;
        }, IntPtr.Zero);
        return result;
    }
}
'@
ConvertTo-Json -Compress -InputObject ([VeraTestWindow]::Find($ProcessId, $Title))
