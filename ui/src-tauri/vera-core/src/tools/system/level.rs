//! Absolute level commands only. Number words are interpreted in this slot,
//! never in the rest of the user's message or a filename.
use super::{Action, Sound};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum Kind {Volume,Brightness}
impl Kind {
    pub fn name(self)->&'static str{match self {Self::Volume=>"system_sound",Self::Brightness=>"system_brightness"}}
}
/// A single, unquoted, imperative or shorthand statement.
pub(super) fn parse(text:&str)->Option<Action>{
    if text.len()>256 || text.contains(['?', '\n','\r',';', '"','«','»','\x00']) {return None}
    let normalized=text.trim().trim_end_matches(['.','!']).trim().to_lowercase();
    let normalized=normalized.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut command=normalized.as_str();
    if let Some(after)=["вера, ","вера ","vera, ","vera "].iter().find_map(|p|command.strip_prefix(p)){command=after;}
    if let Some(after)=["пожалуйста, ","пожалуйста ","please, ","please "].iter().find_map(|p|command.strip_prefix(p)){command=after;}
    if let Some(after)=["установи ","установите ","поставь ","выставь ","сделай ","set the ","set "].iter().find_map(|p|command.strip_prefix(p)){command=after;}
    let (kind,tail)=[
        ("уровень громкости ",Kind::Volume),("громкость звука ",Kind::Volume),("громкость системы ",Kind::Volume),
        ("яркость экрана ",Kind::Brightness),("яркость дисплея ",Kind::Brightness),
        ("system volume ",Kind::Volume),("sound level ",Kind::Volume),("screen brightness ",Kind::Brightness),("display brightness ",Kind::Brightness),
        ("громкость ",Kind::Volume),("звук ",Kind::Volume),("яркость ",Kind::Brightness),
        ("volume ",Kind::Volume),("sound ",Kind::Volume),("brightness ",Kind::Brightness),
    ].into_iter().find_map(|(alias,k)|command.strip_prefix(alias).map(|s|(k,s.trim())))?;
    let tail=["на ","до ","to ","at "].iter().find_map(|p|tail.strip_prefix(p)).unwrap_or(tail).trim();
    let (value,percent)=if let Some(s)=tail.strip_suffix('%'){(s.trim(),true)}else if let Some(s)=[" процентов"," процента"," процент"," percent"," percentage"].iter().find_map(|p| tail.strip_suffix(p)){(s.trim(),true)}else{(tail,false)};
    // Recognize an explicit invalid integer too; report it without routing or changing the system.
    let number=if value.bytes().all(|c|c.is_ascii_digit())&&!value.is_empty(){
        value.parse::<u32>().ok().filter(|n|*n<=100)
    }else if value.strip_prefix('-').is_some_and(|s|!s.is_empty()&&s.bytes().all(|c|c.is_ascii_digit())){
        None
    }else{
        Some(spoken_number(value)?)
    };
    let Some(number)=number.filter(|n|*n<=100)else{return Some(Action::InvalidLevel(kind))};
    let scaled=if !percent&&number<=10 && (value.len()<3||!value.bytes().all(|c|c.is_ascii_digit())){number*10}else{number};
    Some(match kind {Kind::Volume=>Action::Sound(Sound::Volume(scaled)),Kind::Brightness=>Action::Brightness(scaled)})
}
fn spoken_number(s:&str)->Option<u32>{
    const RU:[&str;20]=["ноль","один","два","три","четыре","пять","шесть","семь","восемь","девять","десять","одиннадцать","двенадцать","тринадцать","четырнадцать","пятнадцать","шестнадцать","семнадцать","восемнадцать","девятнадцать"];
    const EN:[&str;20]=["zero","one","two","three","four","five","six","seven","eight","nine","ten","eleven","twelve","thirteen","fourteen","fifteen","sixteen","seventeen","eighteen","nineteen"];
    let numeral=|table:&[&str],word:&str|table.iter().position(|&w|w==word).map(|n|n as u32);
    if s=="сто"||s=="one hundred"||s=="a hundred"{return Some(100)}
    if let Some(n)=numeral(&RU,s).or_else(||numeral(&EN,s)){return Some(n)}
    let normalize_en;
    let input=if s.contains('-') { normalize_en=s.replace('-', " ");normalize_en.as_str()}else{s};
    let (tens,unit)=input.split_once(' ').unwrap_or((input,""));
    let (base,table)=if let Some(base)=["двадцать","тридцать","сорок","пятьдесят","шестьдесят","семьдесят","восемьдесят","девяносто"].iter().position(|&v|v==tens){
        if s.contains('-'){return None}
        ((base as u32+2)*10,&RU[..])
    }else{
        let base=["twenty","thirty","forty","fifty","sixty","seventy","eighty","ninety"].iter().position(|&v|v==tens)?;
        ((base as u32+2)*10,&EN[..])
    };
    if unit.is_empty(){Some(base)}else{numeral(table,unit).filter(|n|*n>0&&*n<10).map(|n|base+n)}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn russian_english_absolute_levels(){
        for (text,kind,value) in [
            ("звук 5","system_sound",50),("громкость пять","system_sound",50),
            ("установи звук на пять процентов","system_sound",5),
            ("Вера, выставь громкость на 37%","system_sound",37),
            ("пожалуйста, яркость десять","system_brightness",100),
            ("яркость 10","system_brightness",100),("яркость пятьдесят процентов","system_brightness",50),
            ("поставь яркость экрана на восемьдесят четыре процента","system_brightness",84),
            ("volume zero","system_sound",0),("set the volume to thirty-five percent","system_sound",35),
            ("sound 5%","system_sound",5),("brightness five","system_brightness",50),
            ("set screen brightness to one hundred percent","system_brightness",100),
            ("громкость 005","system_sound",5),("громкость 11","system_sound",11),
            ("brightness 00","system_brightness",0),
        ]{let a=Action::parse(text).expect(text);assert_eq!(a.name(),kind);assert_eq!(a.arguments()["percent"],value,"{text}");}
    }
    #[test]fn ambiguous_commands_are_not_absolute(){
        for s in ["громкость 5?","не установи звук на 5","как поставить яркость на 50%",
            "звук 5 и яркость 10","звук на 5 процентов тише","установи звук на 5 и выключи компьютер",
            "яркость 50% в файле","volume 10?","tell me how to set volume to five",
            "brightness twenty пять","set volume to 22 percent and then open app",
            "open 10.txt","громкость C:\\file5","set volume to 10.1","\"звук 5\"","volume 5\nbrightness 10"] {
            assert!(super::parse(s).is_none(),"{s}");
        }
        for s in ["яркость 105","звук -1","volume 999999999999999","brightness 101%"] {
            assert!(matches!(Action::parse(s),Some(Action::InvalidLevel(_))),"{s}");
        }
    }
}
