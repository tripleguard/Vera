// Test-only, small standards-based OPC packages. No external utilities or Office required.
const { deflateRawSync, crc32 } = require('node:zlib');
const fs = require('node:fs/promises');
const path = require('node:path');
const enc = v => Buffer.from(v, 'utf8');
function zip(parts) {
    const locals = [], entries = [];
    let offset = 0;
    for (const [k,v] of Object.entries(parts)) {
        const name = enc(k), body = enc(v), data = deflateRawSync(body);
        const header = Buffer.alloc(30), central = Buffer.alloc(46);
        header.writeUInt32LE(0x04034b50); header.writeUInt16LE(20,4); header.writeUInt16LE(8,8);
        header.writeUInt32LE(crc32(body),14); header.writeUInt32LE(data.length,18);
        header.writeUInt32LE(body.length,22); header.writeUInt16LE(name.length,26);
        central.writeUInt32LE(0x02014b50); central.writeUInt16LE(20,4); header.copy(central,6,4,30);
        central.writeUInt32LE(offset,42);
        locals.push(header,name,data); entries.push(central,name);
        offset += header.length + name.length + data.length;
    }
    const index = Buffer.concat(entries), end = Buffer.alloc(22), n = entries.length / 2;
    end.writeUInt32LE(0x06054b50); end.writeUInt16LE(n,8); end.writeUInt16LE(n,10);
    end.writeUInt32LE(index.length,12); end.writeUInt32LE(offset,16);
    return Buffer.concat([...locals,index,end]);
}
const decl='<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';
const of='http://schemas.openxmlformats.org/officeDocument/2006/relationships';
const wr='http://schemas.openxmlformats.org/wordprocessingml/2006/main';
const sx='http://schemas.openxmlformats.org/spreadsheetml/2006/main';
const rel=(items)=>decl+'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'+items.map(([id,type,target,external])=>'<Relationship Id="'+id+'" Type="'+of+'/'+type+'" Target="'+target+'"'+(external?' TargetMode="External"':'')+'/>').join('')+'</Relationships>';
const types=(parts)=>decl+'<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>'+Object.entries(parts).map(([name,type])=>'<Override PartName="/'+name+'" ContentType="application/vnd.openxmlformats-officedocument.'+type+'+xml"/>').join('')+'</Types>';
const para = s => '<w:p><w:r><w:t>'+s+'</w:t></w:r></w:p>';
function word(note='Northern lights · Северное сияние') {
    return zip({
        '[Content_Types].xml':types({'word/document.xml':'wordprocessingml.document.main','word/styles.xml':'wordprocessingml.styles'}),
        '_rels/.rels':rel([['doc','officeDocument','word/document.xml']]),
        'word/document.xml':decl+'<w:document xmlns:w="'+wr+'" xmlns:r="'+of+'"><w:body><w:p><w:pPr><w:pStyle w:val="AuroraHeadline"/></w:pPr><w:r><w:t>Field notes / Полевые заметки</w:t></w:r></w:p>'+para(note)+'<w:tbl><w:tblGrid><w:gridCol/><w:gridCol/></w:tblGrid><w:tr><w:tc>'+para('Station')+'</w:tc><w:tc>'+para('Температура')+'</w:tc></w:tr><w:tr><w:tc>'+para('Рига')+'</w:tc><w:tc>'+para('−7 °C')+'</w:tc></w:tr></w:tbl><w:p><w:hyperlink r:id="link"><w:r><w:t>Reference note</w:t></w:r></w:hyperlink></w:p><w:sectPr/></w:body></w:document>',
        'word/_rels/document.xml.rels':rel([['styles','styles','styles.xml'],['link','hyperlink','https://example.invalid/vera-qa',true]]),
        'word/styles.xml':decl+'<w:styles xmlns:w="'+wr+'"><w:style w:type="paragraph" w:styleId="AuroraHeadline"><w:name w:val="Heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style></w:styles>'
    });
}
const cell=(col,row,v)=>typeof v==='number'?'<c r="'+col+row+'"><v>'+v+'</v></c>':'<c r="'+col+row+'" t="inlineStr"><is><t>'+v+'</t></is></c>';
function book() {
    const pn='xl/worksheets/', one=pn+'sheet1.xml',two=pn+'sheet2.xml', contents={'xl/workbook.xml':'spreadsheetml.sheet.main','xl/sharedStrings.xml':'spreadsheetml.sharedStrings','xl/externalLinks/externalLink1.xml':'spreadsheetml.externalLink'};
    for(const n of [one,two]) contents[n]='spreadsheetml.worksheet';
    const rows=['<row r="1">'+cell('A',1,'Station')+'<c r="B1" t="s"><v>0</v></c>'+cell('C',1,'Latitude')+cell('D',1,'Forecast')+'</row>'];
    for(let i=2;i<=7501;i++) rows.push('<row r="'+i+'">'+cell('A',i,'Sector '+i)+cell('B',i,i%6-3)+cell('C',i,60 + (i%10)/10)+cell('D',i,i%2?'Clear':'Snow')+'</row>');
    const sh=inner=>decl+'<worksheet xmlns="'+sx+'"><sheetData>'+inner+'</sheetData></worksheet>';
    return zip({
      '[Content_Types].xml':types(contents),'_rels/.rels':rel([['doc','officeDocument','xl/workbook.xml']]),
      'xl/workbook.xml':decl+'<workbook xmlns="'+sx+'" xmlns:r="'+of+'"><sheets><sheet name="Weather" sheetId="1" r:id="one"/><sheet name="Сводка" sheetId="2" r:id="two"/></sheets><externalReferences><externalReference r:id="externalData"/></externalReferences></workbook>',
      'xl/_rels/workbook.xml.rels':rel([['one','worksheet','worksheets/sheet1.xml'],['two','worksheet','worksheets/sheet2.xml'],['ss','sharedStrings','sharedStrings.xml'],['externalData','externalLink','externalLinks/externalLink1.xml']]),
      'xl/sharedStrings.xml':decl+'<sst xmlns="'+sx+'" count="1" uniqueCount="1"><si><r><t>Temp</t></r><r><t>erature</t></r></si></sst>',
      'xl/externalLinks/externalLink1.xml':decl+'<externalLink xmlns="'+sx+'" xmlns:r="'+of+'"><externalBook r:id="source"><sheetNames><sheetName val="Other"/></sheetNames></externalBook></externalLink>',
      'xl/externalLinks/_rels/externalLink1.xml.rels':rel([['source','externalLinkPath','https://example.invalid/data.xlsx',true]]),
      [one]:sh(rows.join('')),
      [two]:sh('<row r="1">'+cell('A',1,'Итог')+cell('C',1,'Total')+'</row><row r="2">'+cell('A',2,'November')+'<c r="C2"><f>SUM(20,22)</f><v>42</v></c><c r="D2"><f>[1]Other!A1</f><v>17</v></c></row>')
    });
}
async function seed(root) {
    await fs.mkdir(root,{recursive:true});
    const docs={'Field notes.docx':word(),'Weather.xlsx':book(),'Incomplete.docx':Buffer.from('Incomplete document'),'Legacy.xls':Buffer.from('not an Excel file')};
    for (const [k,v] of Object.entries(docs)) await fs.writeFile(path.join(root,k),v);
    // Ordinary over-limit file: a sparse length marker avoids decompressing or retaining a huge fixture.
    const oversized=await fs.open(path.join(root,'Oversize.docx'),'w');
    try { await oversized.truncate((32<<20)+1); } finally { await oversized.close(); }
    return docs;
}
module.exports={seed,book,word};

// A conventional pre-existing workbook. Cell format, formula and a second leaf must survive editing a single neighboring cell.
function editFixture() {
 const header=decl+'<worksheet xmlns="'+sx+'"><sheetData>';
 return zip({
    '[Content_Types].xml':types({'xl/workbook.xml':'spreadsheetml.sheet.main','xl/worksheets/sheet1.xml':'spreadsheetml.worksheet','xl/worksheets/sheet2.xml':'spreadsheetml.worksheet','xl/styles.xml':'spreadsheetml.styles'}),
    '_rels/.rels':rel([['doc','officeDocument','xl/workbook.xml'],['extra','customXml','customXml/item1.xml']]),
    'customXml/item1.xml':decl+'<note xmlns="urn:vera:qa">Preserve this private extension verbatim.</note>',
    'xl/workbook.xml':decl+'<workbook xmlns="'+sx+'" xmlns:r="'+of+'"><sheets><sheet name="Weather" sheetId="1" r:id="weather"/><sheet name="Reference" sheetId="2" r:id="data"/></sheets></workbook>',
    'xl/_rels/workbook.xml.rels':rel([['weather','worksheet','worksheets/sheet1.xml'],['data','worksheet','worksheets/sheet2.xml'],['styles','styles','styles.xml']]),
    'xl/worksheets/sheet1.xml':header+'<row r="1"><c r="A1" s="1"><v>123.45</v></c><c r="B1" t="inlineStr"><is><t>Original</t></is></c><c r="C1" s="1"><f>A1*2</f><v>246.9</v></c></row></sheetData></worksheet>',
    'xl/worksheets/sheet2.xml':header+'<row r="1">'+cell('A',1,'Untouched')+'</row></sheetData></worksheet>',
    'xl/styles.xml':decl+'<styleSheet xmlns="'+sx+'"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="2" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>'
 });
}
module.exports.editFixture=editFixture;
