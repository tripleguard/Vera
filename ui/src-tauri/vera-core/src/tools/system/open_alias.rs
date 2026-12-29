//! Bare app-opening aliases. No filenames, paths, command lines or fuzzy picks.
pub(super) fn parse(text:&str)->Option<&str>{
    if text.len()>256{return None}
    let original=text.trim().trim_end_matches(['.','!']).trim();
    if original.contains(['?', '\n','\r',';', '.', '/', '\\', ':', '"','«','»','<','>','|','&','*','%','\x00']) {return None}
    let lower=original.to_lowercase();
    let (original,lower)=if let Some(prefix)=["вера, ","вера ","vera, ","vera "].into_iter().find(|p|lower.starts_with(p)){
        (&original[prefix.len()..],&lower[prefix.len()..])
    }else{(original,lower.as_str())};
    let (original,lower)=if let Some(prefix)=["пожалуйста, ","пожалуйста ","please, ","please "].into_iter().find(|p|lower.starts_with(p)){
        (&original[prefix.len()..],&lower[prefix.len()..])
    }else{(original,lower)};
    let prefix=["открой приложение ","запусти приложение ","открой программу ","запусти программу ",
        "open application ","open app ","launch app ","start app ","открой ","запусти ","open ","launch ","start "]
        .into_iter().find(|p|lower.starts_with(p))?;
    let name=original.get(prefix.len()..)?.trim();
    if name.is_empty() || name.len()>120 || !name.chars().all(|c|c.is_alphanumeric()||matches!(c,' '|'_'|'-'|'+'|'(' | ')')){return None}
    let norm=name.to_lowercase();
    let words:Vec<_>=norm.split_whitespace().collect();
    if words.is_empty()||words.len()>6 || words.iter().any(|w|matches!(*w,
        "и"|"или"|"затем"|"потом"|"чтобы"|"не"|"в"|"на"|"из"|"с"|"and"|"or"|"then"|"with"|"in"|"from"|"to"|"the"|"not"
        |"файл"|"файлы"|"папку"|"папка"|"каталог"|"диск"|"документ"|"скрипт"|"команду"|"сайт"|"ссылку"|"страницу"|"браузере"|"проект"
        |"file"|"folder"|"directory"|"drive"|"document"|"script"|"command"|"link"|"site"|"page"|"project"|"web"
        |"все"|"all"|"корзину"|"recycle"|"terminal"|"терминал"|"python"|"powershell"|"cmd"|"bash"
        |"тесты"|"тест"|"тестирование"|"сборку"|"проверку"|"tests"|"test"|"build"|"npm"|"cargo"|"node"|"git"
    )){return None}
    if matches!(norm.as_str(),"сервер"|"server"|"службу"|"service"|"код"|"code"|"скрипты"|"scripts"){return None}
    Some(name)
}
#[cfg(test)]
#[test]fn safe_bare_application_grammar(){
    assert_eq!(parse("открой Блокнот"),Some("Блокнот"));
    assert_eq!(parse("Вера, запусти Visual Studio Code"),Some("Visual Studio Code"));
    assert_eq!(parse("Open Spotify"),Some("Spotify"));
    for s in ["открой Блокнот?","не открой Блокнот","открой Блокнот и сохрани","открой файл отчёт","открой C:\\a.txt","запусти main.py","запусти команду ping","открой сайт Google","open in the built-in browser","launch x & y","open test.bat","запусти тесты","start server","запусти сборку","запусти терминал","открой браузере"]{assert!(parse(s).is_none(),"{s}")}
}
