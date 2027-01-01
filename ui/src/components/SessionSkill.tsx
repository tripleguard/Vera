import { useState, useRef, useCallback, useEffect } from 'react';
import { X } from 'lucide-react';
import { tr } from '../services/i18n';
import { skillRequest, SKILL_CATALOG_EVENT, type SessionSkill } from '../services/skills';
export function useSessionSkill(session:string|null,ready:boolean) {
    const [saved,setSaved]=useState<{id:string;state:SessionSkill}|null>(null);
    const [global,setGlobal]=useState<SessionSkill>(null);
    const latest=useRef({session,ready}),serial=useRef(0),globalSerial=useRef(0);latest.current={session,ready};
    const reload=useCallback(async()=>{
        const {session:id,ready}=latest.current;
        if(!ready)return;
        const n=++serial.current,g=++globalSerial.current;
        const readGlobal=skillRequest<SessionSkill>({type:'global'}).then(state=>{
            if(globalSerial.current===g&&latest.current.ready)setGlobal(state);
        }).catch(()=>{if(globalSerial.current===g)setGlobal(null);});
        const readSession=id?skillRequest<SessionSkill>({type:'session',session_id:id}).then(state=>{
            if(serial.current===n&&latest.current.session===id&&latest.current.ready)setSaved({id,state});
        }).catch(()=>{if(serial.current===n)setSaved(null);}):Promise.resolve();
        await Promise.all([readGlobal,readSession]);
    },[]);
    const set=useCallback((id:string,state:SessionSkill)=>{
        if(id===''){void reload();return;}
        if(latest.current.session===id){++serial.current;setSaved({id,state});}
    },[reload]);
    useEffect(()=>{
        if(!ready)return;
        const read=()=>{void reload();};
        read();window.addEventListener(SKILL_CATALOG_EVENT,read);
        return ()=>{++serial.current;++globalSerial.current;window.removeEventListener(SKILL_CATALOG_EVENT,read);};
    },[session,ready,reload]);
    return {state:ready?(session?(saved?.id===session?saved.state:null):global):null,global:ready?global:null,set,reload};
}
export function SessionSkillChip({state,onOff}:{state:NonNullable<SessionSkill>;onOff:()=>Promise<void>}) {
    const [busy,setBusy]=useState(false),[failed,setFailed]=useState(false);
    const global=state.scope==='global';
    const offLabel=global?tr('Выключить во всех чатах','Turn off in all chats'):tr('Выключить в этом чате','Turn off in this chat');
    return <div className="skill-session-chip" role="group" aria-label={global?tr('Навык всех чатов','All chats skill'):tr('Навык этого чата','Chat skill')}>
        <span title={state.mode||state.name}>@{state.name}{state.mode?' · '+state.mode:''}{global?' · '+tr('Все чаты','All chats'):''}</span>
        <button type="button" disabled={busy} title={offLabel} aria-label={offLabel}
            onClick={()=>{setBusy(true);setFailed(false);void onOff().catch(()=>setFailed(true)).finally(()=>setBusy(false));}}><X size={12}/></button>
        {failed&&<span role="alert">{tr('Не удалось выключить','Could not turn off')}</span>}
    </div>;
}
