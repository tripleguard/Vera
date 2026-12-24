import { invoke } from '@tauri-apps/api/core';

export type RewindScope = {session: string; workspace: string};
export type RewindTarget = RewindScope & {messageId: number};
export type RewindResult = {
    epoch: string; message_id: number; text: string; attachment_id: string | null;
    attachment_name?: string | null; attachment_size?: number | null; attachment_kind?: string | null;
    removed_messages: number; removed_through_id: number; restored_files: number; untracked: string[];
    undo_token: string; undo_available: boolean; workspace: string | null; scope_mismatch: boolean; recovering: boolean;
};
export type RewindCancelResult = {epoch: string; message_id: number; removed_through_id: number; restored_files: number};
const scopeArgs=(scope:RewindScope)=>({session_id:scope.session,workspace:scope.workspace||null});
export function startRewind(target:RewindTarget) {
    return invoke<RewindResult>('agent_session',{action:{type:'rewind_start',...scopeArgs(target),message_id:target.messageId}});
}
export async function loadRewindState(scope:RewindScope):Promise<RewindResult|null> {
    const result=await invoke<{pending?:RewindResult|null}>('agent_session',{action:{type:'rewind_state',...scopeArgs(scope)}});
    return result?.pending??null;
}
export function cancelRewind(scope:RewindScope,token:string) {
    return invoke<RewindCancelResult>('agent_session',{action:{type:'rewind_cancel',...scopeArgs(scope),undo_token:token}});
}
