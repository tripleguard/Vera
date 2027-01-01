# Query or message only isolated Vera windows; a focus fallback clicks only their title bar.
param([int]$ProcessId, [int]$DragOffset=0, [ValidateSet("probe","click","cancel","maximize","restore","focus","backdrop")] [string]$Action="probe")
$ErrorActionPreference='Stop'
# Holding an ordinary second test window behind the chat makes a hide/reopen test independent
# of any unrelated fullscreen app on the developer's desktop. It exits with the owned test.
if ($Action -eq 'backdrop') {
  Add-Type -AssemblyName System.Windows.Forms
  Add-Type -AssemblyName UIAutomationClient
  $owner = [Diagnostics.Process]::GetProcessById($ProcessId)
  $form = New-Object Windows.Forms.Form
  $form.Text = 'Vera widget test'
  $form.ShowInTaskbar = $false
  $form.StartPosition = 'CenterScreen'
  $form.Size = New-Object Drawing.Size(265,110)
  $timer = New-Object Windows.Forms.Timer; $timer.Interval = 200
  $timer.Add_Tick({ if ($owner.HasExited) { $form.Close() } })
  $form.Add_Shown({ $form.Activate(); try{ [Windows.Automation.AutomationElement]::FromHandle($form.Handle).SetFocus() }catch{}; [Console]::WriteLine('ready'); [Console]::Out.Flush(); $timer.Start() })
  try { [void]$form.ShowDialog() } finally { $timer.Dispose(); $form.Dispose(); $owner.Dispose() }
  return
}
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
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] static extern void SwitchToThisWindow(IntPtr h,bool altTab);
    public static IntPtr ChatToFocus;
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h,uint flags);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h,IntPtr order,int x,int y,int cx,int cy,uint flags);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out P p);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int key);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags,int x,int y,uint data,UIntPtr extra);
    // Windows can legally refuse foreground activation to the background
    // launcher. Use one real mouse click, only on the owned chat title bar.
    // Avoid stealing an in-progress click/drag. Restore the original cursor
    // and z-order style, even if the click cannot be delivered.
    public static void FocusOwnedChat() {
      IntPtr chat=ChatToFocus;
      if(chat==IntPtr.Zero || GetForegroundWindow()==chat || !IsWindowVisible(chat) || GetAsyncKeyState(1)<0 || GetAsyncKeyState(2)<0) return;
      R r; P old;
      if(!GetWindowRect(chat,out r)||!GetCursorPos(out old)) return;
      int x=(r.l+r.r)/2, y=r.t+15;
      P point=new P{x=x,y=y};
      bool topmost=(Style(chat,-20).ToInt64()&8)!=0;
      bool raised=false,moved=false,down=false;
      const uint noMoveNoActivate=0x13;
      try {
        if(GetAncestor(WindowFromPoint(point),2)!=chat && !topmost) {
          raised=SetWindowPos(chat,new IntPtr(-1),0,0,0,0,noMoveNoActivate);
          System.Threading.Thread.Sleep(60);
        }
        if(GetAncestor(WindowFromPoint(point),2)!=chat) return;
        moved=SetCursorPos(x,y);
        P cursor;
        if(!moved || !GetCursorPos(out cursor) || cursor.x!=x || cursor.y!=y ||
           GetAncestor(WindowFromPoint(cursor),2)!=chat || GetAsyncKeyState(1)<0 || GetAsyncKeyState(2)<0) return;
        mouse_event(2,0,0,0,UIntPtr.Zero);down=true;
        mouse_event(4,0,0,0,UIntPtr.Zero);down=false;
        System.Threading.Thread.Sleep(100);
      } finally {
        if(down)mouse_event(4,0,0,0,UIntPtr.Zero);
        P cursor;
        if(moved&&GetCursorPos(out cursor)&&cursor.x==x&&cursor.y==y)SetCursorPos(old.x,old.y);
        if(raised)SetWindowPos(chat,new IntPtr(-2),0,0,0,0,noMoveNoActivate);
      }
    }
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr h);
    [DllImport("user32.dll")] static extern bool ShowWindowAsync(IntPtr h,int how);
    [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr h,uint flags);
    [StructLayout(LayoutKind.Sequential)] struct M { public int size; public R monitor,work; public uint flags; }
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern bool GetMonitorInfo(IntPtr h,ref M info);
    static int[] Bounds(IntPtr h){R r;return h!=IntPtr.Zero&&GetWindowRect(h,out r)?new[]{r.l,r.t,r.r,r.b}:null;}
    static void Mouse(IntPtr h,uint msg,int x,int y,bool pressed){
        IntPtr packed=new IntPtr((x&65535)|((y&65535)<<16));
        UIntPtr result; if(SendMessageTimeout(h,msg,new UIntPtr(pressed ? 1u : 0u),packed,2,3000,out result)==IntPtr.Zero)
          throw new Exception("Test grip did not respond");
    }

  public static object Read(int process,int drag,string action) {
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
      if(action=="click"||action=="cancel"){
        int cx=(g.r-g.l)/2,cy=(g.b-g.t)/2;
        Mouse(grip,0x201,cx,cy,true);
        if(action=="cancel") { UIntPtr unused; SendMessageTimeout(grip,0x1f,UIntPtr.Zero,IntPtr.Zero,2,3000,out unused); }
        Mouse(grip,0x202,cx,cy,false);
      }
      if(drag!=0){
        // Only messages to our own isolated overlay. No SendInput, global cursor movement,
        // fake clicks into Explorer/other apps, or reading anything under the widget.
        int cx=(g.r-g.l)/2,cy=(g.b-g.t)/2, end=g.l+cx+drag, endY=g.t+cy;
        Mouse(grip,0x201,cx,cy,true); Mouse(grip,0x200,cx+drag,cy,true);
        GetWindowRect(grip,out g); Mouse(grip,0x202,end-g.l,endY-g.t,false);
        GetWindowRect(w,out r);
      }
    }

    IntPtr chat=IntPtr.Zero;
    while ((chat=FindWindowEx(IntPtr.Zero,chat,null,"Vera"))!=IntPtr.Zero) {
      GetWindowThreadProcessId(chat,out pid);if(pid==process) break;
    }
    if(chat==IntPtr.Zero) throw new Exception("Isolated chat not found");
    if(action=="maximize"||action=="restore") ShowWindowAsync(chat,action=="maximize"?3:9);
    if(action=="focus" && GetForegroundWindow()!=chat) {
      ChatToFocus=chat;
      SetForegroundWindow(chat);System.Threading.Thread.Sleep(60);
      // The launcher is often a background terminal: ask Windows to switch to
      // our validated smoke window like Alt+Tab, without synthesizing keys.
      if(GetForegroundWindow()!=chat) SwitchToThisWindow(chat,true);
    }
    IntPtr fg=GetForegroundWindow();int fgPid;GetWindowThreadProcessId(fg,out fgPid);
    var mon=new M();mon.size=Marshal.SizeOf(typeof(M));GetMonitorInfo(MonitorFromWindow(w,2),ref mon);
    return new{chatVisible=IsWindowVisible(chat)&&!IsIconic(chat),chatMaximized=IsZoomed(chat),gripVisible=grip!=IntPtr.Zero,chatRect=Bounds(chat),foregroundIsChat=fg==chat,foregroundIsOwn=fgPid==process,foregroundRect=Bounds(fg),monitor=new[]{mon.monitor.l,mon.monitor.t,mon.monitor.r,mon.monitor.b},headHit=headHit,gripBelowEdge=below,x=r.l,y=r.t,width=r.r-r.l,height=r.b-r.t,dpi=GetDpiForWindow(w),top=top,hit=hit,transparent=(Style(w,-20).ToInt64()&32)!=0};
  }
}
'@
$result=[SeatProbe]::Read($ProcessId,$DragOffset,$Action)
if ($Action -eq 'focus' -and !$result.foregroundIsChat -and [SeatProbe]::ChatToFocus -ne [IntPtr]::Zero) {
  Add-Type -AssemblyName UIAutomationClient
  try { [Windows.Automation.AutomationElement]::FromHandle([SeatProbe]::ChatToFocus).SetFocus() } catch {}
  if (![SeatProbe]::Read($ProcessId,0,'probe').foregroundIsChat) { [SeatProbe]::FocusOwnedChat() }
  $result=[SeatProbe]::Read($ProcessId,0,'probe')
}
$result|ConvertTo-Json -Compress
