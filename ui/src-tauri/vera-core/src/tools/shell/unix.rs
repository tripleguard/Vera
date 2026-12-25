//! Unix grammar only; the Linux desktop runtime and secure fd-walk are not yet ported.
use super::*;
pub(super) const NAME:&str="Bash";
pub(super) const SYNTAX:&str="Bash: pwd; ls [path]; cd path[ && ls]; cat/head/tail/wc -l file; grep -rn text path; sed -n first,lastp file.";
pub(super) const NAVIGATION_HINT:&str="cd src, cd .. (внутри проекта), cd @/.";
pub(super) fn workflow(en:bool)->&'static str{if en{"Unix: shell uses Bash."}else{"Unix: shell использует Bash."}}
pub(super) fn parse(command:&str)->Option<ReadCommand<'_>>{super::parse_legacy(command)}
pub(super) fn navigation(command:&str)->Option<(&str,Option<&str>)>{super::legacy_navigation(command)}
pub(super) fn render(op:&ReadCommand<'_>,path:&str)->String{super::legacy_render(op,path)}
