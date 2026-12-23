param([int] $ProcessId)
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class VeraMiniDrag {
    private delegate bool Visitor(IntPtr window, IntPtr state);
    [StructLayout(LayoutKind.Sequential)]
    private struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)]
    private struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] private static extern bool EnumWindows(Visitor visitor, IntPtr state);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out int owner);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    private static extern int GetWindowText(IntPtr window, StringBuilder title, int count);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] private static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] private static extern IntPtr GetAncestor(IntPtr window, uint flag);
    [DllImport("user32.dll")] private static extern bool GetCursorPos(out Point point);
    [DllImport("user32.dll")] private static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")]
    private static extern void mouse_event(uint flags, int x, int y, uint data, UIntPtr extra);

    public static void Run(int pid) {
        SetThreadDpiAwarenessContext(new IntPtr(-4));
        IntPtr target = IntPtr.Zero;
        EnumWindows((window, _) => {
            int owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner != pid) return true;
            var title = new StringBuilder(32);
            GetWindowText(window, title, title.Capacity);
            if (title.ToString() != "Vera Widget") return true;
            target = window;
            return false;
        }, IntPtr.Zero);
        Rect bounds;
        Point old;
        if (target == IntPtr.Zero || !GetWindowRect(target, out bounds) || !GetCursorPos(out old))
            throw new InvalidOperationException("Can't find isolated mini window");
        var point = new Point { X=(bounds.Left+bounds.Right)/2, Y=bounds.Top+(bounds.Bottom-bounds.Top)*43/100 };
        if (GetAncestor(WindowFromPoint(point), 2) != target)
            throw new InvalidOperationException("Mini is covered by another window");
        try {
            SetCursorPos(point.X, point.Y);
            Thread.Sleep(90);
            if (GetAncestor(WindowFromPoint(point), 2) != target)
                throw new InvalidOperationException("Mini moved before the pointer test");
            mouse_event(2,0,0,0,UIntPtr.Zero);
            for (int delta=12;delta<=96;delta+=12) {
                SetCursorPos(point.X-delta,point.Y);
                Thread.Sleep(65);
            }
            for (int delta=84;delta>=-12;delta-=12) {
                SetCursorPos(point.X-delta,point.Y);
                Thread.Sleep(65);
            }
        } finally {
            mouse_event(4,0,0,0,UIntPtr.Zero);
            SetCursorPos(old.X,old.Y);
        }
    }
}
'@
[VeraMiniDrag]::Run($ProcessId)
