use super::*;
use quick_xml::{events::{BytesStart,Event},Reader,XmlVersion};
use std::io::SeekFrom;
const REL:&str="http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG:&str="http://schemas.openxmlformats.org/package/2006/relationships";
const TYPES:&str="http://schemas.openxmlformats.org/package/2006/content-types";
const WB:&str="xl/workbook.xml";const WR:&str="xl/_rels/workbook.xml.rels";const CT:&str="[Content_Types].xml";
const XLS:&str="application/vnd.openxmlformats-officedocument.spreadsheetml.";
pub(super) fn open(mut file:File)->Res<ZipArchive<File>>{
 // Bound the central directory before allocating ZIP metadata. No split archives, ZIP64 or executable prefix.
 let total=file.metadata().map_err(|_|IO)?.len();if total<22{return Err(INVALID)}if total>32<<20{return Err(LIMIT)}
 let len=total.min(65_557) as usize;file.seek(SeekFrom::End(-(len as i64))).map_err(|_|IO)?;
 let mut tail=vec![0;len];file.read_exact(&mut tail).map_err(|_|IO)?;
 let p=(0..=len-22).rev().find(|&p|tail[p..].starts_with(b"PK\x05\x06")&&p+22+u16::from_le_bytes([tail[p+20],tail[p+21]]) as usize==len).ok_or(INVALID)?;
 let n=u16::from_le_bytes(tail[p+10..p+12].try_into().unwrap()) as usize;
 let cd=u32::from_le_bytes(tail[p+12..p+16].try_into().unwrap()) as u64;
 let off=u32::from_le_bytes(tail[p+16..p+20].try_into().unwrap()) as u64;
 if n>2048||cd>512<<10||off+cd!=total-len as u64+p as u64||tail[p+4..p+8]!=[0;4]||tail[p+8..p+10]!=tail[p+10..p+12]{return Err(LIMIT)}
 file.rewind().map_err(|_|IO)?;let mut z=ZipArchive::new(file).map_err(|_|INVALID)?;
 if z.len()!=n{return Err(INVALID)}let mut bytes=0u64;let mut names=HashSet::new();
 for i in 0..n{let f=z.by_index_raw(i).map_err(|_|INVALID)?;let name=f.name().map_err(|_|INVALID)?;if name.len()>512||name.contains(['\\',':','\0'])||name.starts_with('/')||name.split('/').any(|p|p==".."||p==".")||f.encrypted()||!names.insert(name.to_ascii_lowercase()){return Err(INVALID)}
 if f.size()>32<<20{return Err(LIMIT)}bytes=bytes.checked_add(f.size()).ok_or(LIMIT)?;if bytes>128<<20{return Err(LIMIT)}
 let s=name.to_ascii_lowercase();if ["_xmlsignatures/","xl/externallinks/","xl/activex/","xl/macrosheets/","xl/queries/","xl/querytables/"].iter().any(|k|s.starts_with(k))||s.contains("vbaproject")||s=="xl/connections.xml"||s=="xl/calcchain.xml"{return Err(COMPLEX)}
 }Ok(z)
}
pub(super) fn version(z:&mut ZipArchive<File>)->Res<Version>{let mut v=vec![];for i in 0..z.len(){let f=z.by_index_raw(i).map_err(|_|INVALID)?;v.push((f.name().map_err(|_|INVALID)?.into_owned(),f.crc32(),f.size()));}Ok(Version(v))}
pub(super) fn read<R:Read>(r:&mut R,limit:u64)->Res<String>{let mut v=String::new();r.take(limit+1).read_to_string(&mut v).map_err(|_|INVALID)?;if v.len() as u64>limit{return Err(LIMIT)}Ok(v)}
fn part(z:&mut ZipArchive<File>,p:&str)->Res<String>{let mut f=z.by_name(p).map_err(|_|INVALID)?;if f.size()>1<<20{return Err(LIMIT)}read(&mut f,1<<20)}
pub(super) fn attr(t:&BytesStart<'_>,k:&str)->Res<Option<String>>{for a in t.attributes(){let a=a.map_err(|_|INVALID)?;if a.key.as_ref()==k{return Ok(Some(a.normalized_value(XmlVersion::Implicit1_0).map_err(|_|INVALID)?.into_owned()))}}Ok(None)}
// Bounded event walker; positions refer to the unmodified UTF-8 bytes.
pub(super) fn scan(s:&str,mut visit:impl FnMut(&Event<'_>,usize,usize,usize)->Res<()>)->Res<()>{
 let mut r=Reader::from_str(s);let mut depth=0usize;let mut roots=0;let mut count=0;loop{
 let lo=r.buffer_position() as usize;let e=r.read_event().map_err(|_|INVALID)?;let hi=r.buffer_position() as usize;count+=1;if count>1_000_000||depth>96{return Err(LIMIT)}
 if let Event::End(_)=e{depth=depth.checked_sub(1).ok_or(INVALID)?}
 match &e {Event::DocType(_)=>return Err(COMPLEX),Event::Start(t)|Event::Empty(t)=>{if t.len()>65536{return Err(LIMIT)}if depth==0{roots+=1;}},Event::Eof=>return if depth==0&&roots==1{Ok(())}else{Err(INVALID)},_=>{}}
 visit(&e,lo,hi,depth)?;if matches!(e,Event::Start(_)){depth+=1}
 }}
struct Sheet{name:String,id:u32,part:String}
pub(super) struct Book{sheets:Vec<Sheet>,ids:HashSet<String>,w:String,r:String,t:String,types:HashSet<String>,aw:String,ar:String,at:String,root:Option<String>}
impl Book{
 pub(super) fn fresh()->Res<Self>{let mut p=super::super::office::empty_xlsx_parts();Ok(Self{sheets:vec![],ids:Default::default(),types:Default::default(),w:format!(r#"<workbook xmlns="{SHEET}" xmlns:r="{REL}"><sheets></sheets></workbook>"#),r:format!(r#"<Relationships xmlns="{PKG}"></Relationships>"#),t:p.remove(0).1,root:Some(p.remove(0).1),aw:String::new(),ar:String::new(),at:String::new()})}
 pub(super) fn load(z:&mut ZipArchive<File>)->Res<Self>{let w=part(z,WB)?;let r=part(z,WR)?;let t=part(z,CT)?;
 let mut ids=HashSet::new();let mut map=BTreeMap::new();let mut types=HashSet::new();let mut book_type=false;
 scan(&t,|e,_,_,d|{if let Event::Start(x)|Event::Empty(x)=e{if d==0&&(x.name().as_ref()!="Types"||attr(x,"xmlns")?.as_deref()!=Some(TYPES)){return Err(INVALID)}
 if d==1&&x.name().as_ref()=="Override"{let p=attr(x,"PartName")?.ok_or(INVALID)?;let ty=attr(x,"ContentType")?.ok_or(INVALID)?;if p=="/xl/workbook.xml"{book_type=ty==format!("{XLS}sheet.main+xml")}if !types.insert(p){return Err(INVALID)} if ty.to_ascii_lowercase().contains("macroenabled"){return Err(COMPLEX)}}}Ok(())})?;
 if !book_type{return Err(INVALID)}
 scan(&r,|e,_,_,d|{if let Event::Start(x)|Event::Empty(x)=e{if d==0&&(x.name().as_ref()!="Relationships"||attr(x,"xmlns")?.as_deref()!=Some(PKG)){return Err(INVALID)}
 if d==1&&x.name().as_ref()=="Relationship"{let id=attr(x,"Id")?.ok_or(INVALID)?;if !ids.insert(id.clone()){return Err(INVALID)}
 let ty=attr(x,"Type")?.ok_or(INVALID)?;let target=attr(x,"Target")?.ok_or(INVALID)?;if attr(x,"TargetMode")?.as_deref()==Some("External"){return Err(COMPLEX)}
 if ty==format!("{REL}/worksheet"){let p=if target.starts_with('/') {target.trim_start_matches('/').to_owned()}else{format!("xl/{target}")};
 if !p.starts_with("xl/worksheets/")||p.split('/').any(|x|x==".."||x==".")||!p.ends_with(".xml")||z.index_for_name(&p).is_none(){return Err(INVALID)}map.insert(id,p);}}}Ok(())})?;
 let mut sheets=vec![];let mut in_sheets=false;let mut parts=HashSet::new();let mut sheet_ids=HashSet::new();let mut sheet_names=HashSet::new();
 scan(&w,|e,_,_,d|{match e{Event::Start(x)|Event::Empty(x)=>{if d==0&&(x.name().as_ref()!="workbook"||attr(x,"xmlns")?.as_deref()!=Some(SHEET)){return Err(COMPLEX)}
 if d==1{in_sheets=x.name().as_ref()=="sheets";if matches!(x.name().as_ref(),"workbookProtection"|"externalReferences"|"fileSharing"){return Err(COMPLEX)}}
 if d==2&&in_sheets&&x.name().as_ref()=="sheet"{let name=attr(x,"name")?.ok_or(INVALID)?;xml::sheet_name(&name)?;let id=attr(x,"sheetId")?.ok_or(INVALID)?.parse::<u32>().map_err(|_|INVALID)?;
 let part=map.get(&attr(x,"r:id")?.ok_or(COMPLEX)?).ok_or(COMPLEX)?.clone();
 if !sheet_ids.insert(id)||!sheet_names.insert(name.to_lowercase())||!parts.insert(part.clone())||sheets.len()>=256{return Err(INVALID)}sheets.push(Sheet{name,id,part});}},Event::End(_) if d==1=>in_sheets=false,_=>{}}Ok(())})?;
 if sheets.is_empty(){return Err(INVALID)}
 Ok(Self{sheets,ids,w,r,t,types,aw:String::new(),ar:String::new(),at:String::new(),root:None})}
 pub(super) fn names(&self)->Vec<String>{self.sheets.iter().map(|s|s.name.clone()).collect()}
 pub(super) fn lookup(&self,n:&str)->Option<&str>{self.sheets.iter().find(|s|s.name.to_lowercase()==n.to_lowercase()).map(|s|s.part.as_str())}
 pub(super) fn add(&mut self,n:&str,z:Option<&ZipArchive<File>>)->Res<String>{if self.sheets.len()>=256{return Err(LIMIT)}
 let id=self.sheets.iter().map(|s|s.id).max().unwrap_or(0).checked_add(1).ok_or(LIMIT)?;
 let rid=(1..8192).map(|i|format!("rId{i}")).find(|v|!self.ids.contains(v)).ok_or(LIMIT)?;self.ids.insert(rid.clone());
 let target=(1..8192).map(|i|format!("worksheets/sheet{i}.xml")).find(|t|{let p=format!("xl/{t}");z.is_none_or(|z|z.index_for_name(&p).is_none())&&!self.types.contains(&format!("/{p}"))}).ok_or(LIMIT)?;
 let p=format!("xl/{target}");self.types.insert(format!("/{p}"));
 self.aw+=&format!(r#"<sheet name="{}" sheetId="{id}" xmlns:r="{REL}" r:id="{rid}"/>"#,quick_xml::escape::escape(n));
 self.ar+=&format!(r#"<Relationship Id="{rid}" Type="{REL}/worksheet" Target="{target}"/>"#);
 self.at+=&format!(r#"<Override PartName="/{p}" ContentType="{XLS}worksheet+xml"/>"#);
 self.sheets.push(Sheet{name:n.to_owned(),id,part:p.clone()});Ok(p)}
 pub(super) fn output(&self,create:bool)->Res<BTreeMap<String,String>>{
 let mut w=self.w.clone();let mut cs=None;let mut sheets_end=None;let mut calc_point=None;
 scan(&w,|e,lo,hi,d|{match e{Event::End(x) if d==1&&x.name().as_ref()=="sheets"=>sheets_end=Some(lo),
 Event::Empty(x) if d==1&&x.name().as_ref()=="calcPr"=>{let mut b=String::from("<calcPr");for a in x.attributes(){let a=a.map_err(|_|INVALID)?;if !matches!(a.key.as_ref(),"fullCalcOnLoad"|"forceFullCalc"){let k=a.key.as_ref();let v=a.normalized_value(XmlVersion::Implicit1_0).map_err(|_|INVALID)?;b+=&format!(r#" {k}="{}""#,quick_xml::escape::escape(v));}}b+=r#" fullCalcOnLoad="1" forceFullCalc="1"/>"#;cs=Some((lo,hi,b));},
 Event::Start(x) if d==1&&x.name().as_ref()=="calcPr"=>return Err(COMPLEX),
 Event::Start(x)|Event::Empty(x) if d==1&&matches!(x.name().as_ref(),"oleSize"|"customWorkbookViews"|"pivotCaches"|"smartTagPr"|"smartTagTypes"|"webPublishing"|"fileRecoveryPr"|"webPublishObjects"|"extLst")=>{calc_point.get_or_insert(lo);},
 Event::End(_) if d==0=>{calc_point.get_or_insert(lo);},_=>{}} Ok(())})?;
 let (lo,hi,calc)=cs.unwrap_or_else(||{let i=calc_point.unwrap_or(w.len());(i,i,r#"<calcPr fullCalcOnLoad="1" forceFullCalc="1"/>"#.to_string())});
 let s=sheets_end.ok_or(INVALID)?;if lo<s{return Err(INVALID)}w.replace_range(lo..hi,&calc);w.insert_str(s,&self.aw);
 let mut result=BTreeMap::from([(WB.into(),w)]);
 if create||!self.aw.is_empty(){for (p,src,tag,add) in [(WR,&self.r,"Relationships",&self.ar),(CT,&self.t,"Types",&self.at)]{
 let mut end=None;scan(src,|e,lo,_,d|{if let Event::End(t)=e{if d==0&&t.name().as_ref()==tag{end=Some(lo)}}Ok(())})?;
 let mut data=src.clone();data.insert_str(end.ok_or(INVALID)?,add);result.insert(p.into(),data);}}
 if let Some(root)=&self.root{result.insert("_rels/.rels".into(),root.clone());}Ok(result)
 }
}
