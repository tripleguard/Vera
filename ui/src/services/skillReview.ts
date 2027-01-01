export type Origin = {kind:string;repository?:string; revision?:string; path?:string; reference?:string};
export type SkillEntry = {
    name:string; title:string; description:string; source:string; enabled?:boolean; managed?:boolean;
    allowed_tools:string[]; activation:string; model_profile:string; argument_hint?:string; license?:string;
    compatibility?:string; skill_type?:string; scope?:string; can_rollback?:boolean; revision?:string; origin?:Origin|null;
};
export type SessionSkill = {name:string; mode?:string|null; revision?:string; scope?:'session'|'global'}|null;
export type Mutation = 'install'|'create'|'update'|'rollback'|'enable'|'disable'|'remove';
type Discover = {type:'discover';url:string};
type Refresh = {type:'refresh';name:string};
export type PreviewAction = {type:'preview';operation:Mutation;name?:string; path?:string;repository?:string;revision?:string;reference?:string;content?:string;attachment_id?:string;session_id?:string};
export type ReviewAction = Discover|Refresh|PreviewAction;
export type Discovery = {repository:string;revision:string;paths:string[];reference:string;recommended?:string|null};
export type Review = {
    preview_token?:string; previewToken?:string;operation?:Mutation;name?:string;skill:SkillEntry;content:string;
    source?:Origin|null; previousContent?:string|null; revision?:string; previousRevision?:string|null;
    files?:{path:string;size:number;sha256:string;change?:string}[];warnings?:string[];
};
// Linear prefix/suffix trim, not an O(n²) general diff. The raw before and
// after documents remain accessible, including their original line endings.
export function changedLines(before:string,after:string):string {
    const a=before.split('\n'),b=after.split('\n');
    let first=0,ae=a.length,be=b.length;
    while(first<ae&&first<be&&a[first]===b[first])first++;
    while(ae>first&&be>first&&a[ae-1]===b[be-1]){ae--;be--;}
    if(ae===first&&be===first)return '';
    return ['@@ '+(first+1)+' @@',...a.slice(first,ae).map(line=>'- '+line),...b.slice(first,be).map(line=>'+ '+line)].join('\n');
}
// An event from model tooling can only ask the user to *review*. It can never commit,
// grant permissions, open a path, or attach a different chat's private document.
export function chatReviewAction(value:unknown,session:string):ReviewAction|null {
    if(!value||typeof value!=='object')return null;
    const a=value as Record<string,unknown>;
    if(a.type==='refresh' && typeof a.name==='string')return {type:'refresh',name:a.name};
    if(a.type==='discover' && typeof a.url==='string')return {type:'discover',url:a.url};
    if(a.type!=='preview'||!['install','create','update','rollback','enable','disable','remove'].includes(String(a.operation)))return null;
    const action:PreviewAction={type:'preview',operation:a.operation==='create'?'install':a.operation as Mutation};
    for(const field of ['name','path','repository','revision','reference','content','attachment_id'] as const) {
        const val=a[field]; if(typeof val==='string')action[field]=val;
    }
    if(action.attachment_id)action.session_id=session;
    return action;
}
