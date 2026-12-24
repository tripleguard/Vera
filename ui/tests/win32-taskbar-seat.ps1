# Read-only probe: no cursor movement, simulated clicks or Explorer modifications.
param([int]$ProcessId)
$ErrorActionPreference='Stop'
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class SeatProbe {
  [StructLayout(LayoutKind.Sequential)] struct R { public int l,t,r,b; }
  [StructLayout(LayoutKind.Sequential)] struct P { public int x,y; }
  [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr p,IntPtr after,string cls,string title);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out R r);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out int pid);
  [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll",EntryPoint="GetWindowLongPtrW")] static extern IntPtr Style(IntPtr h,int index);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(P p);
  public static object Read(int process) {
    SetThreadDpiAwarenessContext(new IntPtr(-4));
    IntPtr w=IntPtr.Zero; int pid;
    while ((w=FindWindowEx(IntPtr.Zero,w,null,"Vera Widget"))!=IntPtr.Zero) {
      GetWindowThreadProcessId(w,out pid); if(pid==process) break;
    }
    R r; if(w==IntPtr.Zero || !GetWindowRect(w,out r)) throw new Exception("Isolated widget not found");
    int? top=null; int? hit=null;
    foreach(var cls in new[]{"Shell_TrayWnd","Shell_SecondaryTrayWnd"}) {
      IntPtr bar=IntPtr.Zero; R b;
      while((bar=FindWindowEx(IntPtr.Zero,bar,cls,null))!=IntPtr.Zero) {
        if(GetWindowRect(bar,out b) && r.l>=b.l && r.l<b.r && b.b-b.t < b.r-b.l && Math.Abs(b.t-r.t)<(r.b-r.t)) {
           top=b.t;
           var target=WindowFromPoint(new P{x=(r.l+r.r)/2, y=b.t+3});
           GetWindowThreadProcessId(target,out pid); hit=pid;
        }
      }
    }
    return new{x=r.l,y=r.t,width=r.r-r.l,height=r.b-r.t,dpi=GetDpiForWindow(w),top=top,hit=hit,transparent=(Style(w,-20).ToInt64()&32)!=0};
  }
}
'@
[SeatProbe]::Read($ProcessId)|ConvertTo-Json -Compress
