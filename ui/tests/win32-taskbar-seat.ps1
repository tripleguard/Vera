# Read-only probe: no cursor movement, simulated clicks or Explorer modifications.
param([int]$ProcessId, [int]$DragOffset=0)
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
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr w,uint cmd);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr w,uint msg,UIntPtr wp,IntPtr lp,uint flags,uint timeout,out UIntPtr result);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
    static IntPtr Handle(IntPtr owner,int process) {
      IntPtr h=IntPtr.Zero;int p;
      while((h=FindWindowEx(IntPtr.Zero,h,"Static","Vera Seat Grip"))!=IntPtr.Zero){
        GetWindowThreadProcessId(h,out p); if(p==process && GetWindow(h,4)==owner && IsWindowVisible(h)) return h;
      }
      return IntPtr.Zero;
    }
    static void Mouse(IntPtr h,uint msg,int x,int y,bool pressed){
        IntPtr packed=new IntPtr((x&65535)|((y&65535)<<16));
        UIntPtr result; if(SendMessageTimeout(h,msg,new UIntPtr(pressed ? 1u : 0u),packed,2,3000,out result)==IntPtr.Zero)
          throw new Exception("Test grip did not respond");
    }

  public static object Read(int process,int drag) {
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
    var grip=Handle(w,process); R g; int? headHit=null; bool below=false;
    if(grip!=IntPtr.Zero && GetWindowRect(grip,out g)){
      var hitHead=WindowFromPoint(new P{x=(g.r+g.l)/2,y=(g.b+g.t)/2});
      GetWindowThreadProcessId(hitHead,out pid);headHit=pid; below=top.HasValue && g.b>top.Value;
      if(drag!=0){
        // Only messages to our own isolated overlay. No SendInput, global cursor movement,
        // fake clicks into Explorer/other apps, or reading anything under the widget.
        int cx=(g.r-g.l)/2,cy=(g.b-g.t)/2, end=g.l+cx+drag, endY=g.t+cy;
        Mouse(grip,0x201,cx,cy,true); Mouse(grip,0x200,cx+drag,cy,true);
        GetWindowRect(grip,out g); Mouse(grip,0x202,end-g.l,endY-g.t,false);
        GetWindowRect(w,out r);
      }
    }

    return new{headHit=headHit,gripBelowEdge=below,x=r.l,y=r.t,width=r.r-r.l,height=r.b-r.t,dpi=GetDpiForWindow(w),top=top,hit=hit,transparent=(Style(w,-20).ToInt64()&32)!=0};
  }
}
'@
[SeatProbe]::Read($ProcessId,$DragOffset)|ConvertTo-Json -Compress
