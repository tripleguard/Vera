//! Windows monitor brightness methods (WMI). Works only for displays exposing
//! the native root\wmi brightness provider; no external process or admin elevation.
use super::{AtomicBool, Ordering, ToolResult};
use windows::{
    core::{w, BSTR, Error, PCWSTR, Result},
    Win32::System::{
        Com::{CoCreateInstance,CoInitializeEx,CoUninitialize,CoSetProxyBlanket,CLSCTX_INPROC_SERVER,COINIT_MULTITHREADED,EOAC_NONE,RPC_C_AUTHN_LEVEL_CALL,RPC_C_IMP_LEVEL_IMPERSONATE},
        Variant::{VARIANT,VT_ARRAY,VT_UI1},
        Ole::{SafeArrayGetDim,SafeArrayGetLBound,SafeArrayGetUBound,SafeArrayGetElement},
        Wmi::{IWbemLocator,IWbemServices,IWbemClassObject,IEnumWbemClassObject,IWbemCallResult,WbemLocator,WBEM_FLAG_CONNECT_USE_MAX_WAIT,WBEM_FLAG_FORWARD_ONLY,WBEM_FLAG_RETURN_IMMEDIATELY}
    }
};
struct Apartment;
impl Apartment {
    fn enter()->Result<Self>{unsafe{CoInitializeEx(None,COINIT_MULTITHREADED).ok()?};Ok(Self)}
}
impl Drop for Apartment {fn drop(&mut self){unsafe{CoUninitialize()}}}

fn connect()->Result<IWbemServices>{
    unsafe{
        let locator:IWbemLocator=CoCreateInstance(&WbemLocator,None,CLSCTX_INPROC_SERVER)?;
        let empty=BSTR::new();
        let svc=locator.ConnectServer(&BSTR::from(r"ROOT\WMI"),&empty,&empty,&empty,WBEM_FLAG_CONNECT_USE_MAX_WAIT.0,&empty,None)?;
        // Standard local WMI proxy authentication: NTLM with current logon credentials,
        // never alter the process-wide COM security policy or supply another identity.
        const AUTHN_WINNT:u32=10;
        const AUTHZ_NONE:u32=0;
        CoSetProxyBlanket(&svc,AUTHN_WINNT,AUTHZ_NONE,PCWSTR::null(),RPC_C_AUTHN_LEVEL_CALL,RPC_C_IMP_LEVEL_IMPERSONATE,None,EOAC_NONE)?;
        Ok(svc)
    }
}
fn query(svc:&IWbemServices,sql:&str)->Result<IEnumWbemClassObject>{
    unsafe{
        let e=svc.ExecQuery(&BSTR::from("WQL"),&BSTR::from(sql),WBEM_FLAG_FORWARD_ONLY|WBEM_FLAG_RETURN_IMMEDIATELY,None)?;
        // The returned enumerator is a separate proxy.
        CoSetProxyBlanket(&e,10,0,PCWSTR::null(),RPC_C_AUTHN_LEVEL_CALL,RPC_C_IMP_LEVEL_IMPERSONATE,None,EOAC_NONE)?;
        Ok(e)
    }
}
fn next(e:&IEnumWbemClassObject)->Result<Option<IWbemClassObject>>{
    let mut objects=[None];let mut len=0u32;
    let status=unsafe{e.Next(1500,&mut objects,&mut len)};
    status.ok()?;
    // WBEM_S_TIMEDOUT is successful as HRESULT, but is not end-of-enumeration.
    if len==0 && status.0!=1{return Err(Error::from_hresult(windows::core::HRESULT(0x800705B4u32 as i32)))}
    Ok(objects[0].take())
}
fn prop(obj:&IWbemClassObject,field:PCWSTR)->Result<VARIANT>{
    let mut v=VARIANT::default();unsafe{obj.Get(field,0,&mut v,None,None)?};Ok(v)
}
fn string(obj:&IWbemClassObject,field:PCWSTR)->Result<BSTR>{BSTR::try_from(&prop(obj,field)?)}
struct Display {name:BSTR,path:BSTR}
enum Selection{One(Display),None,Multiple}
fn display(svc:&IWbemServices)->Result<Selection>{
    let e=query(svc,"SELECT * FROM WmiMonitorBrightnessMethods WHERE Active=TRUE")?;
    let Some(one)=next(&e)? else{return Ok(Selection::None)};
    if next(&e)?.is_some(){return Ok(Selection::Multiple)}
    let name=string(&one,w!("InstanceName"))?;
    let path=string(&one,w!("__RELPATH"))?;
    if name.is_empty()||path.is_empty(){return Ok(Selection::None)}
    Ok(Selection::One(Display{name,path}))
}
fn actual(svc:&IWbemServices,d:&Display)->Result<Option<u32>>{
    let e=query(svc,"SELECT * FROM WmiMonitorBrightness WHERE Active=TRUE")?;
    for _ in 0..16{
        let Some(m)=next(&e)? else{return Ok(None)};
        if string(&m,w!("InstanceName"))?==d.name{
            let value=u32::try_from(&prop(&m,w!("CurrentBrightness"))?)?;
            return Ok((value<=100).then_some(value))
        }
    }
    Ok(None)
}
/// Do not request zero if the display does not advertise zero in its native levels.
fn zero_advertised(svc:&IWbemServices,d:&Display)->Result<bool>{
    let e=query(svc,"SELECT * FROM WmiMonitorBrightness WHERE Active=TRUE")?;
    for _ in 0..16{
        let Some(m)=next(&e)? else{return Ok(false)};
        if string(&m,w!("InstanceName"))?!=d.name{continue}
        let levels=prop(&m,w!("Level"))?;
        if levels.vt()!=(VT_ARRAY|VT_UI1){return Ok(false)}
        unsafe{
            let array=levels.Anonymous.Anonymous.Anonymous.parray;
            if array.is_null() || SafeArrayGetDim(array)!=1{return Ok(false)}
            let lo=SafeArrayGetLBound(array,1)?;
            let hi=SafeArrayGetUBound(array,1)?;
            if hi<lo||hi.saturating_sub(lo)>=256{return Ok(false)}
            for i in lo..=hi{
                let mut n:u8=255;
                SafeArrayGetElement(array,&i,(&mut n as *mut u8).cast())?;
                if n==0{return Ok(true)}
            }
        }
        return Ok(false)
    }
    Ok(false)
}
fn prepare_input(svc:&IWbemServices,value:u32)->Result<IWbemClassObject>{
    unsafe{
        let mut class=None;
        svc.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"),Default::default(),None,Some(&mut class),None)?;
        let class=class.ok_or_else(||Error::from_hresult(windows::core::HRESULT(0x80004005u32 as i32)))?;
        let mut signature=None;
        class.GetMethod(w!("WmiSetBrightness"),0,&mut signature,std::ptr::null_mut())?;
        let inp=signature.ok_or_else(||Error::from_hresult(windows::core::HRESULT(0x80004005u32 as i32)))?.SpawnInstance(0)?;
        // An existing instance's property type is fixed; vtType must be zero
        // per IWbemClassObject::Put. Only the local parameter object is written.
        // WMI maps CIM uint32 to Automation VT_I4 (not VT_UI4).
        inp.Put(w!("Timeout"),0,&VARIANT::from(1i32),0)?;
        inp.Put(w!("Brightness"),0,&VARIANT::from(value as u8),0)?;
        Ok(inp)
    }
}
fn set(svc:&IWbemServices,d:&Display,value:u32,stop:&AtomicBool)->Result<Option<u32>>{
    let inp=prepare_input(svc,value)?;
    unsafe{
        if stop.load(Ordering::Acquire){return Ok(None)}
        let mut call:Option<IWbemCallResult>=None;
        svc.ExecMethod(&d.path,&BSTR::from("WmiSetBrightness"),WBEM_FLAG_RETURN_IMMEDIATELY,None,&inp,None,Some(&mut call))?;
        let call=call.ok_or_else(||Error::from_hresult(windows::core::HRESULT(0x80004005u32 as i32)))?;
        CoSetProxyBlanket(&call,10,0,PCWSTR::null(),RPC_C_AUTHN_LEVEL_CALL,RPC_C_IMP_LEVEL_IMPERSONATE,None,EOAC_NONE)?;
        let out=call.GetResultObject(3000)?;
        let ret=u32::try_from(&prop(&out,w!("ReturnValue"))?)?;
        Ok(Some(ret))
    }
}
pub(super) fn execute(value:u32,stop:&AtomicBool)->ToolResult{
    let unavailable=||ToolResult::error("brightness_unavailable","Поддерживаемый экран для управления яркостью не найден.");
    let not_confirmed=||ToolResult::partial("windows_unconfirmed","Windows не подтвердила изменение яркости.".into());
    let Ok(_com)=Apartment::enter()else{return unavailable()};
    let Ok(svc)=connect()else{return unavailable()};
    let d=match display(&svc){
        Ok(Selection::One(d))=>d,
        Ok(Selection::Multiple)=>return ToolResult::needs_input("ambiguous_display","Найдено несколько экранов с управлением яркостью. Укажите нужный экран.".into()),
        _=>return unavailable(),
    };
    if value>100||actual(&svc,&d).ok().flatten().is_none(){return unavailable()}
    if value==0&&!zero_advertised(&svc,&d).unwrap_or(false){return ToolResult::needs_input("unsupported_brightness_level","Экран не подтверждает нулевую яркость. Укажите уровень от 1 до 100 процентов.".into())}
    if stop.load(Ordering::Acquire){return ToolResult::error("cancelled","Действие отменено до отправки Windows.")}
    if !matches!(set(&svc,&d,value,stop),Ok(Some(0))){return not_confirmed()}
    // Allow the provider's 1-second transition, but do not claim exact success
    // based solely on a successful method invocation.
    let mut last=None;
    for _ in 0..5{
        if stop.load(Ordering::Acquire){return not_confirmed()}
        last=actual(&svc,&d).ok().flatten().or(last);
        if last==Some(value){return ToolResult::ok(format!("Яркость установлена на {value}%."))}
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    if let Some(found)=last{ToolResult::partial("brightness_rounded",format!("Windows сообщила фактическую яркость {found}%."))}else{not_confirmed()}
}
#[test]
#[ignore="Read-only hardware capability probe; never changes brightness"]
fn windows_brightness_capability_read_only(){
    let _com=Apartment::enter().unwrap();
    let svc=match connect(){Ok(s)=>s,Err(_)=>{println!("WMI brightness provider unavailable");return}};
    match display(&svc){
        Ok(Selection::One(d))=>{
            assert!(actual(&svc,&d).unwrap().is_some(),"current level is readable");
            // Exercise the real provider class/method definition and input VARIANT
            // conversion without performing ExecMethod or changing the display.
            let input=prepare_input(&svc,37).unwrap();
            assert_eq!(u32::try_from(&prop(&input,w!("Brightness")).unwrap()).unwrap(),37);
            assert_eq!(u32::try_from(&prop(&input,w!("Timeout")).unwrap()).unwrap(),1);
            println!("WMI active display and real method inputs validated; no execution");
        },
        Ok(Selection::Multiple)=>println!("Multiple WMI displays; no implicit selection"),
        _=>println!("No supported WMI display"),
    }
}
