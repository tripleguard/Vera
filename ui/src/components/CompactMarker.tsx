import { useEffect, useId, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { tr } from '../services/i18n';

export type SnapshotScope={key:string;session:string;epoch:string;active:string};
type Marker={id:string;after_id:number};
type Snapshot={reference:string;fallback:boolean};
const invokeSession=<T,>(action:object)=>invoke<T>('agent_session',{action});

export function useMarkers(scope:SnapshotScope|null) {
    const [data,setData]=useState<{key:string;rows:Map<number,Marker[]>}|null>(null);
    const key=scope?JSON.stringify([scope.key,scope.epoch,scope.active]):'';
    useEffect(()=>{
        let live=true;
        if(scope)void invokeSession<Marker[]>({type:'context_markers',session_id:scope.session,epoch:scope.epoch}).then(result=>{
            if(!live)return;
            const rows=new Map<number,Marker[]>();
            for(const row of result){const list=rows.get(row.after_id)??[];list.push(row);rows.set(row.after_id,list);}
            setData({key,rows});
        }).catch(()=>{if(live)setData(null);});
        return ()=>{live=false;};
    },[key]);
    return data?.key===key?data.rows:null;
}

export function CompactMarker({scope,marker}:{scope:SnapshotScope;marker:Marker}){
    const [open,setOpen]=useState(false),[snapshot,setSnapshot]=useState<Snapshot|null>(null),[failed,setFailed]=useState(false);
    const panel=useId();
    useEffect(()=>{
        if(!open||snapshot)return;
        let live=true;
        setFailed(false);
        void invokeSession<Snapshot>({type:'context_snapshot',session_id:scope.session,epoch:scope.epoch,checkpoint_id:marker.id})
            .then(value=>{if(live)setSnapshot(value);}).catch(()=>{if(live)setFailed(true);});
        return ()=>{live=false;};
    },[open,snapshot,scope.session,scope.epoch,marker.id]);
    return <div className="compact-marker" data-checkpoint={marker.id}>
        <button className="compact-marker-toggle" type="button" aria-expanded={open} aria-controls={panel}
            onClick={()=>setOpen(value=>!value)}><span>{tr('Контекст сжат','Context compacted')}</span></button>
        <div hidden={!open} id={panel} className="compact-marker-summary">
            {snapshot?<>{snapshot.fallback&&<small>{tr('Резервная выборка цитат (без пересказа модели).','Extractive fallback (no model-written summary).')}</small>}
                <p className="compact-summary-text">{snapshot.reference}</p></>
                :open?<span role="status">{failed?tr('Не удалось открыть сводку.','Could not open this summary.'):tr('Загружаем…','Loading…')}</span>:null}
        </div>
    </div>;
}
