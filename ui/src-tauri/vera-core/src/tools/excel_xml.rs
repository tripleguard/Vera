use super::*;
use super::book::{scan,attr};
use quick_xml::{events::Event,escape::escape};
const MAX_ROW:u32=1048576;const MAX_COL:u32=16384;
pub(super) fn sheet_name(s:&str)->Res<()>{if s.trim().is_empty()||s.encode_utf16().count()>31||s.starts_with('\'')||s.ends_with('\'')||s.contains(['\\','/','?','*',':','[',']'])||!super::super::office::valid_text(s){Err(RANGE)}else{Ok(())}}
fn address(s:&str)->Res<(u32,u32)>{let s=s.as_bytes();let i=s.iter().take_while(|c|c.is_ascii_alphabetic()).count();
 if i==0||i>3||i==s.len()||s[i]==b'0'||s.len()>10||!s[i..].iter().all(u8::is_ascii_digit){return Err(RANGE)}
 let col=s[..i].iter().fold(0,|acc,&c|acc*26+u32::from(c.to_ascii_uppercase()-b'A'+1));let row=std::str::from_utf8(&s[i..]).unwrap().parse::<u32>().map_err(|_|RANGE)?;
 if row>MAX_ROW||col>MAX_COL{return Err(RANGE)}Ok((row,col))}
fn change_start(change:&Change)->Res<(u32,u32)>{
    let Some((from,to))=change.start.split_once(':') else{return address(&change.start)};
    let start=address(from)?;let end=address(to)?;
    let height=change.values.len() as u32;let width=change.values.first().map_or(0,Vec::len) as u32;
    if height==0||width==0||start.0+height-1!=end.0||start.1+width-1!=end.1{return Err("shape")}
    Ok(start)
}
fn label(row:u32,mut col:u32)->String{let mut b=vec![];while col>0{col-=1;b.push((b'A'+(col%26) as u8) as char);col/=26;}let mut s=b.into_iter().rev().collect::<String>();s.push_str(&row.to_string());s}
fn formula(s:&str)->Res<&str>{let s=s.strip_prefix('=').unwrap_or(s).trim();if s.is_empty()||s.len()>1024||!s.is_ascii(){return Err(RANGE)}
 // Only same-sheet cell references, numbers, arithmetic and a small set of pure functions.
 static TOK:LazyLock<Regex>=LazyLock::new(||Regex::new(r"(?i)\A(?:([A-Z]+)\s*\(|(\$?[A-Z]{1,3}\$?[1-9][0-9]*)|([0-9]+(?:\.[0-9]+)?)|([()+*/,:^\-=<>% \t]))").unwrap());
 let mut rem=s;let mut level=0;while !rem.is_empty(){let c=TOK.captures(rem).ok_or(RANGE)?;if let Some(f)=c.get(1){if !matches!(f.as_str().to_ascii_uppercase().as_str(),"SUM"|"AVERAGE"|"MIN"|"MAX"|"COUNT"|"COUNTA"|"ROUND"|"ABS"|"IF"|"AND"|"OR"|"SUMIF"|"COUNTIF"|"PRODUCT"|"MEDIAN"){return Err(RANGE)}level+=1;}
 if let Some(a)=c.get(2){address(&a.as_str().replace('$',""))?;}
 if let Some(t)=c.get(4){match t.as_str(){"("=>level+=1,")"=>{level-=1;if level<0{return Err(RANGE)}},_=>{}}}if level>24{return Err(RANGE)}rem=&rem[c.get(0).unwrap().end()..];}if level!=0{return Err(RANGE)}Ok(s)}
pub(super) fn cell_body(v:&Value)->Res<(&'static str,String)>{Ok(match v {
 Value::Null=>("","".into()),Value::Bool(b)=>("b",format!("<v>{}</v>",u8::from(*b))),
 Value::Number(n)=>("",format!("<v>{n}</v>")),
 Value::String(s) if s.len()<=16*1024&&super::super::office::valid_text(s)=>("inlineStr",format!(r#"<is><t xml:space="preserve">{}</t></is>"#,escape(s))),
 Value::Object(o) if o.len()==1=>("",format!("<f>{}</f>",escape(formula(o.get("formula").and_then(Value::as_str).ok_or(RANGE)?)?))),
 _=>return Err(RANGE)})}
type Cells<'v>=BTreeMap<u32,&'v Value>;type Rows<'v>=BTreeMap<u32,Cells<'v>>;
fn cell(r:u32,c:u32,v:&Value,s:Option<&str>)->Res<String>{let (t,body)=cell_body(v)?;let mut a=format!(r#" r="{}""#,label(r,c));if let Some(s)=s{if !s.bytes().all(|b|b.is_ascii_digit()){return Err(INVALID)}a+=&format!(r#" s="{s}""#)}
 if !t.is_empty(){a+=&format!(r#" t="{t}""#)}Ok(if body.is_empty(){format!("<c{a}/>")}else{format!("<c{a}>{body}</c>")})}
fn cells(row:u32,cs:Cells<'_>)->Res<String>{let mut s=String::new();for(c,v)in cs{s+=&cell(row,c,v,None)?;}Ok(s)}
fn rows(rs:Rows<'_>)->Res<String>{let mut s=String::new();for(r,cs)in rs{s+=&format!(r#"<row r="{r}">{}</row>"#,cells(r,cs)?);}Ok(s)}
fn row_number(t:&quick_xml::events::BytesStart<'_>,prev:u32)->Res<u32>{let r=attr(t,"r")?.map(|s|s.parse::<u32>().map_err(|_|INVALID)).transpose()?.unwrap_or(prev+1);if r<=prev||r>MAX_ROW{return Err(INVALID)}Ok(r)}
pub(super) fn patch_sheet(data:&str,changes:&[&Change],out:&mut impl Write)->Res<()>{
 let mut in_data=false;let mut last=0u32;let mut block=0;let mut touched_limit=0;
 scan(data,|e,_,_,d|{
 match e{Event::Start(t)|Event::Empty(t)=>{let n=t.name();let n=n.as_ref();if d==0&&(n!="worksheet"||attr(t,"xmlns")?.as_deref()!=Some(SHEET)){return Err(COMPLEX)}
 if d==1{in_data=n=="sheetData";if in_data{block+=1} if matches!(n,"sheetProtection"|"tableParts"|"mergeCells"|"scenarios"|"dataValidations"|"extLst") {return Err(COMPLEX)} }
 if in_data&&d==2 {if n!="row"{return Err(COMPLEX)}last=row_number(t,last)?;}
 if in_data&&d==4&&n=="f"&&attr(t,"t")?.is_some_and(|s|s!="normal"){return Err(COMPLEX)}
 },Event::End(_) if d==1=>in_data=false,_=>{}}Ok(())})?;
 if block!=1{return Err(INVALID)}
 let mut edits=Rows::new();for change in changes{let (r,c)=if change.start.eq_ignore_ascii_case("append"){(last+1,1)}else{change_start(change)?};
 for(i,vals)in change.values.iter().enumerate(){let row=r+i as u32;if row>MAX_ROW{return Err(RANGE)}last=last.max(row);let cs=edits.entry(row).or_default();
 for(j,v)in vals.iter().enumerate(){let col=c+j as u32;if col>MAX_COL{return Err(RANGE)}if cs.insert(col,v).is_some(){return Err("overlap")}touched_limit+=1;if touched_limit>4096{return Err(LIMIT)}}}}
 let mut cursor=0;let mut replace=|lo:usize,hi:usize,text:&str|->Res<()>{if lo<cursor||hi<lo{return Err(INVALID)}out.write_all(data[cursor..lo].as_bytes()).map_err(|_|IO)?;out.write_all(text.as_bytes()).map_err(|_|IO)?;cursor=hi;Ok(())};
 let mut row=0;let mut col=0;let mut cs=Cells::new();let mut replacement=None;in_data=false;
 scan(data,|e,lo,hi,d|{match e{
 Event::Start(t)|Event::Empty(t)=>{let n=t.name();let n=n.as_ref();let empty=matches!(e,Event::Empty(_));
 if d==1{in_data=n=="sheetData";if n=="dimension"{if !empty{return Err(COMPLEX)}replace(lo,hi,"")?;}
 if in_data&&empty{replace(lo,hi,&format!("<sheetData>{}</sheetData>",rows(std::mem::take(&mut edits))?))?;in_data=false;}}
 if in_data&&d==2&&n=="row"{row=row_number(t,row)?;col=0;let ahead=edits.split_off(&row);let before=std::mem::replace(&mut edits,ahead);
 if !before.is_empty(){replace(lo,lo,&rows(before)?)?;}cs=edits.remove(&row).unwrap_or_default();
 if !cs.is_empty(){let mut tag=String::from("<row");for at in t.attributes(){let a=at.map_err(|_|INVALID)?;if a.key.as_ref()=="spans"{continue}let key=a.key.as_ref();let v=a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map_err(|_|INVALID)?;tag+=&format!(r#" {key}="{}""#,escape(v));}tag.push('>');if empty{tag+=&cells(row,std::mem::take(&mut cs))?;tag+="</row>";}replace(lo,hi,&tag)?;}}
 if in_data&&d==3{if n!="c"{return Err(COMPLEX)}let (r,c)=attr(t,"r")?.map(|s|address(&s)).transpose()?.unwrap_or((row,col+1));if r!=row||c<=col||c>MAX_COL{return Err(INVALID)}col=c;
 if !cs.is_empty(){let ahead=cs.split_off(&col);let before=std::mem::replace(&mut cs,ahead);if !before.is_empty(){replace(lo,lo,&cells(row,before)?)?;}
 if let Some(v)=cs.remove(&col){for a in t.attributes(){if !matches!(a.map_err(|_|INVALID)?.key.as_ref(),"s"|"r"|"t"){return Err(COMPLEX)}}
 let text=cell(row,col,v,attr(t,"s")?.as_deref())?;if empty{replace(lo,hi,&text)?;}else{replacement=Some((lo,text));}}}}
 if replacement.is_some()&&d==4&&!matches!(n,"is"|"v"|"f"){return Err(COMPLEX)}
 },Event::End(t)=>{let n=t.name();match (in_data,d,n.as_ref()){
 (true,3,"c")=>{if let Some((start,text))=replacement.take(){replace(start,hi,&text)?;}},
 (true,2,"row")=>{if !cs.is_empty(){replace(lo,lo,&cells(row,std::mem::take(&mut cs))?)?}},
 (true,1,"sheetData")=>{if !edits.is_empty(){replace(lo,lo,&rows(std::mem::take(&mut edits))?)?;}in_data=false;},_=>{}}},_=>{}}Ok(())})?;
 if !edits.is_empty()||replacement.is_some(){return Err(INVALID)}out.write_all(data[cursor..].as_bytes()).map_err(|_|IO)
}
