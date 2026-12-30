/** Office files and what the original reads from them. `record.ts` names these recordings. */
import { strToU8, zipSync } from 'fflate';
import {
  columnIndex, decodeXmlEntities, officeBlocks, officeHtml, officeMarkdown, xmlEvents, type OfficeBlock, type OfficeFormat,
} from '../../../../src/main/artifacts/local/office-originals';
import samples from './samples.json';

const PICTURE = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');
const W = 'xmlns:w="w" xmlns:r="r"';

type Parts = Record<string, string | Uint8Array>;

export function zip(parts: Parts, level: 0 | 6 = 6): Buffer {
  const entries = Object.fromEntries(Object.entries(parts).map(([name, value]) => [name, typeof value === 'string' ? strToU8(value) : value]));
  return Buffer.from(zipSync(entries, { level, mtime: '2000-01-02T03:04:06Z' }));
}

function rels(entries: { id: string; target: string; type?: string; external?: boolean }[]): string {
  return `<?xml version="1.0"?><Relationships>${entries.map((entry) => `<Relationship Id="${entry.id}" Type="http://x/${entry.type ?? 'part'}" Target="${entry.target}"${entry.external ? ' TargetMode="External"' : ''}/>`).join('')}</Relationships>`;
}

function changed(archive: Buffer, change: (copy: Buffer) => void): Buffer {
  const copy = Buffer.from(archive);
  change(copy);
  return copy;
}

/** Where an entry's data starts, by its first header, and where its line in the directory is. */
function placesOf(archive: Buffer, name: string): { data: number; directory: number } {
  const nameAt = archive.indexOf(Buffer.from(name));
  const directory = archive.lastIndexOf(Buffer.from(name)) - 46;
  return { data: nameAt + Buffer.byteLength(name) + archive.readUInt16LE(nameAt - 30 + 28), directory };
}

const paragraph = (text: string, properties = '') => `<w:p><w:pPr>${properties}</w:pPr><w:r><w:t>${text}</w:t></w:r></w:p>`;
const item = (level: string, numId: string, text: string) => paragraph(text, `<w:numPr><w:ilvl w:val="${level}"/><w:numId w:val="${numId}"/></w:numPr>`);
const word = (body: string, extra: Parts = {}) => zip({ 'word/document.xml': `<w:document ${W} xmlns:a="y"><w:body>${body}</w:body></w:document>`, ...extra });

const NUMBERING = `<w:numbering ${W}>`
  + '<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="lowerLetter"/></w:lvl></w:abstractNum>'
  + '<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl><w:lvl w:ilvl="1"><w:numFmt/></w:lvl><w:lvl w:ilvl="x"><w:numFmt w:val="decimal"/></w:lvl><w:lvl w:ilvl="2"><w:numFmt w:val="none"/></w:lvl></w:abstractNum>'
  + '<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num><w:num w:numId="3"><w:abstractNumId w:val="9"/></w:num><w:num w:numId="4"><w:abstractNumId/></w:num>'
  + '</w:numbering>';

const STYLES = `<w:styles ${W}>`
  + '<w:style w:type="paragraph" w:styleId="berschrift1"><w:name w:val=" Heading  1 "/></w:style>'
  + '<w:style w:styleId="Deep"><w:name w:val="heading 9"/></w:style><w:style w:styleId="T"><w:name w:val="Title"/></w:style><w:style w:styleId="S"><w:name w:val="Subtitle"/></w:style>'
  + '<w:style w:styleId="ListBullet"><w:name w:val="List Bullet"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style>'
  + '<w:style w:styleId="MyBullet"><w:basedOn w:val="ListBullet"/></w:style>'
  + '<w:style w:styleId="Second"><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr></w:style>'
  + '<w:style w:styleId="Loop"><w:basedOn w:val="Loop"/></w:style><w:style><w:name w:val="heading 2"/></w:style>'
  + '</w:styles>';

const RICH_WORD = zip({
  '[Content_Types].xml': '<Types/>',
  'word/styles.xml': `\uFEFF${STYLES}`,
  'word/numbering.xml': NUMBERING,
  'word/_rels/document.xml.rels': rels([
    { id: 'link', target: 'https://example.com/docs?a=1&amp;b=2', external: true },
    { id: 'bad', target: 'javascript:alert(1)', external: true },
    { id: 'mail', target: 'MAILTO:dev@example.com', external: true },
    { id: 'pic', target: 'media/image 1\u{1F3A8}.png' },
    { id: 'rooted', target: '/word/media/./b.PNG' },
    { id: 'up', target: '../word/media/.png' },
    { id: 'text', target: 'media/notes.txt' },
    { id: 'gone', target: 'media/gone.png' },
  ]),
  'word/media/image 1\u{1F3A8}.png': PICTURE,
  'word/media/./b.PNG': PICTURE,
  'word/media/.png': PICTURE,
  'word/media/notes.txt': 'no picture',
  'word/document.xml': `<w:document ${W} xmlns:mc="x" xmlns:a="y" xmlns:v="v"><w:body>${[
    paragraph('Rollout plan', '<w:pStyle w:val="berschrift1"/>'),
    paragraph('Deep', '<w:pStyle w:val="Deep"/>'),
    paragraph('The title', '<w:pStyle w:val="T"/>'),
    paragraph('Below it', '<w:pStyle w:val="S"/>'),
    '<w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Bold </w:t></w:r><w:r><w:rPr><w:i w:val="on"/></w:rPr><w:t>italic</w:t></w:r><w:r><w:rPr><w:b w:val="0"/><w:i w:val="None"/></w:rPr><w:t xml:space="preserve"> plain &amp; &#x263A;</w:t></w:r><w:r><w:t> joined</w:t></w:r></w:p>',
    '<w:p><w:b/><w:r><w:rPr><w:b/><w:i/></w:rPr><w:t xml:space="preserve"> both \n</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">  </w:t></w:r></w:p>',
    '<w:p><w:r><w:t xml:space="preserve">Kept </w:t></w:r><w:del><w:r><w:delText>gone</w:delText></w:r></w:del><w:r><w:instrText>PAGE</w:instrText></w:r><w:ins><w:r><w:t>added</w:t></w:r></w:ins></w:p>',
    '<w:p><w:moveFrom><w:r><w:t>moved</w:t></w:r></w:moveFrom><w:moveTo><w:r><w:t>moved</w:t></w:r></w:moveTo></w:p>',
    '<w:p><w:hyperlink r:id="link"><w:r><w:t>Docs</w:t></w:r></w:hyperlink><w:hyperlink r:id="bad"><w:r><w:t> script</w:t></w:r></w:hyperlink><w:hyperlink r:id="mail"><w:r><w:t xml:space="preserve"> mail </w:t></w:r></w:hyperlink><w:hyperlink w:anchor="x"><w:r><w:t>here</w:t></w:r></w:hyperlink></w:p>',
    item('0', '1', 'First bullet'), item('1', '1', 'Lettered'), item('0', '2', 'First step'), item('1', '2', 'No format'), item('2', '2', 'None'), item('0', '3', 'No such list'), item('0', '4', 'No abstract'), item('0', '0', 'Taken out'),
    item('99', '1', 'Deep'), item('abc', '1', 'Alpha'), item('-3', '1', 'Beta'), item('1.5', '1', 'Half'), item('0x2', '1', 'Hex'), item('', '1', 'Empty'),
    paragraph('From the style', '<w:pStyle w:val="ListBullet"/>'), paragraph('From its base', '<w:pStyle w:val="MyBullet"/>'), paragraph('Second level', '<w:pStyle w:val="Second"/>'), paragraph('Loop', '<w:pStyle w:val="Loop"/>'),
    '<w:p><w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:t>Choice text</w:t></mc:Choice><mc:Fallback><w:t>Fallback text</w:t></mc:Fallback></mc:AlternateContent></w:r></w:p>',
    '<w:p><w:pPr><w:tabs><w:tab w:val="left"/></w:tabs></w:pPr><w:r><w:t>a</w:t><w:tab/><w:t>b</w:t><w:br/><w:t>c</w:t><w:cr/><w:t>d</w:t><w:noBreakHyphen/><w:t>e</w:t></w:r></w:p>',
    '<w:tbl><w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:p><w:r><w:t>Phase</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Owner | lead \\</w:t></w:r></w:p></w:tc></w:tr>'
      + '<w:tr><w:tc><w:p><w:r><w:t>Beta</w:t></w:r></w:p><w:p/><w:p><w:r><w:t>two</w:t></w:r></w:p></w:tc><w:tc><w:tbl><w:tr><w:tc><w:p><w:r><w:t>in</w:t></w:r></w:p></w:tc><w:tc/><w:tc><w:p><w:r><w:t>ner</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:tc></w:tr>'
      + '<w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:p><w:r><w:drawing><a:blip r:embed="pic"/></w:drawing></w:r></w:p></w:tc></w:tr></w:tbl><w:tbl/>',
    '<w:tbl><w:tr><w:trPr><w:tblHeader w:val="false"/></w:trPr><w:tc><w:p><w:r><w:t>plain</w:t></w:r></w:p></w:tc></w:tr></w:tbl>',
    '<w:p><w:r><w:drawing><a:blip r:embed="pic"/></w:drawing><w:t>with text</w:t></w:r></w:p>',
    '<w:p><w:r><w:pict><v:imagedata r:id="rooted"/></w:pict><a:blip r:embed="up"/><a:blip r:embed="text"/><a:blip r:embed="gone"/><a:blip r:embed="link"/><a:blip embed="pic"/></w:r></w:p>',
    '<w:p><w:r><w:t>outer </w:t><w:txbxContent><w:p><w:r><w:t>box</w:t></w:r></w:p></w:txbxContent><w:t>after</w:t></w:r></w:p>',
    '<w:p><w:r><w:t>&lt;script&gt;alert("1")&lt;/script&gt;</w:t></w:r></w:p>',
  ].join('')}</w:body></w:document>`,
});

const SHEETS_XMLNS = 'xmlns="s" xmlns:r="r"';
function workbook(sheets: [name: string, rows: string, state?: string][], extra: Parts = {}, target = (file: string) => `worksheets/${file}`): Buffer {
  const file = (index: number) => `sheet${sheets.length - index}.xml`;
  return zip({
    'xl/workbook.xml': `<workbook ${SHEETS_XMLNS}><sheets>${sheets.map(([name, , state], index) => `<sheet name="${name}" sheetId="${index + 1}" r:id="rId${index + 1}"${state ? ` state="${state}"` : ''}/>`).join('')}</sheets></workbook>`,
    'xl/_rels/workbook.xml.rels': rels(sheets.map((_, index) => ({ id: `rId${index + 1}`, target: target(file(index)) }))),
    ...Object.fromEntries(sheets.map(([, rows], index) => [`xl/worksheets/${file(index)}`, `<worksheet ${SHEETS_XMLNS}><sheetData>${rows}</sheetData></worksheet>`])),
    ...extra,
  });
}
const SHARED = `<sst ${SHEETS_XMLNS}><si><t>Region</t></si><si><r><t>North</t></r><r><rPr><b/></rPr><t xml:space="preserve"> East</t></r></si><si><t>Total</t><rPh><t>PHONETIC</t></rPh></si></sst>`;
const cells = (...raw: string[]) => `<row r="1">${raw.map((value) => `<c><v>${value}</v></c>`).join('')}</row>`;
const NUMBERS = [
  '8.800000000000001', '1.2345678901234567E-5', '3414.4', '1234567890123455', '-1234567890123455', '1234567890123445', '1234567890123465', '123456789012345678901234567890', '0.1234567890123456789',
  '9999999999999999', '0.0000000000000000000000001234567890123456', '1.2345678901234567E+300', '1.2345678901234567E+400', '12345678901234567 apples', '0x1234567890123456', '2.5000000000000005', '-0.00000000000000000',
];
const manySheets = (count: number) => Array.from({ length: count }, (_, index): [string, string] => [`S${index + 1}`, `<row><c><v>${index}</v></c></row>`]);

const P = 'xmlns:p="p" xmlns:a="a" xmlns:r="r"';
const shape = (type: string | null, paragraphs: string[]) => `<p:sp>${type === null ? '' : `<p:nvSpPr><p:nvPr><p:ph${type === '' ? '' : ` type="${type}"`}/></p:nvPr></p:nvSpPr>`}<p:txBody>${paragraphs.join('')}</p:txBody></p:sp>`;
const line = (text: string, level = '', style = '') => `<a:p><a:pPr${level ? ` lvl="${level}"` : ''}/><a:r><a:rPr${style}/><a:t>${text}</a:t></a:r></a:p>`;
const slide = (tree: string) => `<p:sld ${P}><p:cSld><p:spTree>${tree}</p:spTree></p:cSld></p:sld>`;
const DECK = zip({
  'ppt/presentation.xml': `<p:presentation ${P}><p:sldIdLst><p:sldId id="256" r:id="rId7"/><p:sldId id="257" r:id="rId8"/><p:sldId id="258" r:id="rId9"/><p:sldId id="259" r:id="none"/><p:sldId id="260" r:id="rId10"/></p:sldIdLst></p:presentation>`,
  'ppt/_rels/presentation.xml.rels': rels([{ id: 'rId7', target: 'slides/slide2.xml' }, { id: 'rId8', target: 'slides/slide1.xml' }, { id: 'rId9', target: 'slides/missing.xml' }, { id: 'rId10', target: 'slides/slide3.xml' }]),
  'ppt/slides/slide2.xml': slide(shape('ctrTitle', [line('Launch'), line(' review ')]) + shape('subTitle', [line('Q3', '2')]) + shape('sldNum', [line('1')]) + shape(null, [line('Drawn', '1', ' b="1" i="true"')])),
  'ppt/slides/_rels/slide2.xml.rels': rels([{ id: 'rId2', target: '../notesSlides/notesSlide1.xml', type: 'notesSlide' }]),
  'ppt/notesSlides/notesSlide1.xml': slide(shape('sldImg', []) + shape('body', [line('Open with the numbers'), line('Then &lt;pause&gt;')]) + shape(null, [line('not a note')]) + shape('sldNum', [line('1')])),
  'ppt/slides/slide1.xml': slide(shape('title', [line('Risks')]) + shape('body', [line('Supply', '', ' b="1"'), line('Hiring', '1'), line('  '), '<a:p><a:r><a:t>two</a:t></a:r><a:br/><a:r><a:t>lines</a:t></a:r></a:p>']) + shape('', [line('No type')])
    + '<p:pic><p:blipFill><a:blip r:embed="img"/></p:blipFill></p:pic><p:pic><p:blipFill><a:blip r:embed="img"/></p:blipFill></p:pic>'
    + '<p:graphicFrame><a:tbl><a:tr><a:tc><a:txBody><a:p><a:r><a:t>H</a:t></a:r></a:p></a:txBody></a:tc><a:tc/></a:tr><a:tr><a:tc><a:txBody><a:p><a:r><a:t> a </a:t></a:r></a:p><a:p><a:r><a:t>b</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl></p:graphicFrame>'),
  'ppt/slides/_rels/slide1.xml.rels': rels([{ id: 'img', target: '../media/image1.png', type: 'image' }, { id: 'n', target: '../notesSlides/none.xml', type: 'notesSlide' }]),
  'ppt/slides/slide3.xml': slide(shape('body', [line('No title')]) + '<p:sp><p:txBody><a:p><a:r><a:t>o</a:t></a:r></a:p><p:sp><p:txBody><a:p><a:r><a:t>i</a:t></a:r></a:p></p:txBody></p:sp></p:txBody></p:sp>'),
  'ppt/media/image1.png': PICTURE,
});
function deckOf(count: number): Buffer {
  const numbers = Array.from({ length: count }, (_, index) => index + 1);
  return zip({
    'ppt/presentation.xml': `<p:presentation ${P}><p:sldIdLst>${numbers.map((number) => `<p:sldId id="${number}" r:id="r${number}"/>`).join('')}</p:sldIdLst></p:presentation>`,
    'ppt/_rels/presentation.xml.rels': rels(numbers.map((number) => ({ id: `r${number}`, target: 'slides/slide1.xml' }))),
    'ppt/slides/slide1.xml': slide(shape('title', [line('Same')])),
  });
}

const PLAIN_WORD = word(paragraph('Fits'), { 'word/styles.xml': STYLES, 'docProps/app.xml': '<Properties>unused</Properties>' });

/** Four parts that say they are 60 MB each, so that the last one, the text itself, is over the limit for all. */
function overTheTotal(): Buffer {
  const names = ['word/styles.xml', 'word/numbering.xml', 'word/_rels/document.xml.rels', 'word/document.xml'];
  const archive = zip(Object.fromEntries(names.map((name) => [name, `<w:document>${paragraph('x')}</w:document>`])), 0);
  return changed(archive, (copy) => names.forEach((name) => copy.writeUInt32LE(60_000_000, placesOf(copy, name).directory + 24)));
}

function answer(format: OfficeFormat, bytes: Buffer) {
  const { blocks, pictures } = officeBlocks(format, bytes);
  return { blocks, pictures: pictures.map((picture) => [picture.path, picture.bytes.length]), html: officeHtml(blocks, format), markdown: officeMarkdown(blocks, 'a-->b--!>.docx') };
}

const plain = (text: string) => ({ text, bold: false, italic: false, href: null });

export const office = {
  'office-files': {
    call: (format: OfficeFormat, archive: string) => answer(format, Buffer.from(archive, 'base64')),
    inputs: ([
      ['docx', RICH_WORD],
      ['docx', PLAIN_WORD],
      ['docx', zip({ 'word/document.xml': `<w:document>${paragraph('Stored')}</w:document>` }, 0)],
      ['docx', word('')],
      ['docx', word('<w:p><w:r><w:t>never closed')],
      ['docx', word('</w:p></w:tc></w:tr></w:tbl></w:hyperlink><w:tr/><w:tc/><w:r><w:t>loose</w:t></w:r><w:pStyle/><w:p><w:r><w:t>end</w:t></w:r></w:p>')],
      // Closed more often than opened, so that an element to skip opens at a depth of -1, and one at 0.
      ['docx', word(`${'</w:x>'.repeat(4)}<w:del>${paragraph('shown')}</w:del>${paragraph('after')}`)],
      ['docx', word(`${'</w:x>'.repeat(3)}<w:del>${paragraph('skipped')}</w:del>${paragraph('after')}`)],
      ['docx', Buffer.concat([Buffer.alloc(100, 'x'), PLAIN_WORD])],
      ['docx', overTheTotal()],
      ['docx', Buffer.from('plain text, not a zip')],
      ['docx', Buffer.alloc(0)],
      ['docx', zip({})],
      ['docx', zip({ 'readme.txt': 'hello' })],
      ['docx', Buffer.concat([PLAIN_WORD, Buffer.from('a comment nobody counted')])],
      ['docx', PLAIN_WORD.subarray(0, PLAIN_WORD.length - 30)],
      // An entry no page needs is ruined, then one that it does need.
      ['docx', changed(PLAIN_WORD, (copy) => copy.fill(0xff, placesOf(copy, 'docProps/app.xml').data, placesOf(copy, 'docProps/app.xml').data + 8))],
      ['docx', changed(PLAIN_WORD, (copy) => copy.fill(0xff, placesOf(copy, 'word/styles.xml').data, placesOf(copy, 'word/styles.xml').data + 8))],
      // A checksum that is wrong, a size that is too small, one that is too large, and one no data can reach.
      ['docx', changed(PLAIN_WORD, (copy) => copy.writeUInt32LE(7, placesOf(copy, 'word/document.xml').directory + 16))],
      ['docx', changed(PLAIN_WORD, (copy) => copy.writeUInt32LE(120, placesOf(copy, 'word/document.xml').directory + 24))],
      ['docx', changed(PLAIN_WORD, (copy) => copy.writeUInt32LE(4000, placesOf(copy, 'word/document.xml').directory + 24))],
      ['docx', changed(PLAIN_WORD, (copy) => copy.writeUInt32LE(40_000_000, placesOf(copy, 'docProps/app.xml').directory + 24))],
      // A way of packing that nothing reads, for an entry no page needs and for one it does.
      ['docx', changed(PLAIN_WORD, (copy) => copy.writeUInt16LE(12, placesOf(copy, 'docProps/app.xml').directory + 10))],
      ['docx', changed(PLAIN_WORD, (copy) => copy.writeUInt16LE(12, placesOf(copy, 'word/document.xml').directory + 10))],
      ['xlsx', workbook([
        ['Summary', '<row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>2</v></c></row><row r="2"><c r="A2" t="s"><v>1</v></c><c r="C2"><f>SUM(1,2)</f><v>3</v></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>Inline</t></is></c><c r="B3" t="b"><v>1</v></c><c r="C3" t="e"><v>#DIV/0!</v></c></row><row/>'],
        ['Hidden', cells('42'), 'hidden'], ['Very', cells('43'), 'veryHidden'], ['Shown &amp; so', cells('44'), 'visible'], ['Empty', ''],
        ['Odd', '<row><c r="B1" t="b"><v>0</v></c><c><v>after</v></c><c r="A1" t="b"><v>x</v></c><c r="aa1"><v>27</v></c><c r="12"><v>no column</v></c><c><v>next</v></c><c r=""><v>empty name</v></c><c r="GR1"><v>200th</v></c><c r="GS1"><v>too far</v></c></row><row><c t="s"><v></v></c><c t="s"><v>9</v></c><c t="s"><v>1.0</v></c><c t="s"><v>1.5</v></c><c t="s"><v>-1</v></c><c t="s"><v>x</v></c></row><c><v>no row</v></c>'],
      ], { 'xl/sharedStrings.xml': SHARED })],
      ['xlsx', workbook([['Numbers', cells(...NUMBERS) + cells('1').replace('<c>', '<c t="n">')], ['Text', '<row><c t="str"><v>1234567890123456789</v></c></row>']])],
      ['xlsx', workbook([['Rooted', cells('1')], ['Too', cells('2')]], {}, (file) => (file === 'sheet1.xml' ? `/xl/worksheets/${file}` : `../xl/worksheets/${file}`))],
      ['xlsx', workbook([['Hidden', cells('1'), 'hidden']])],
      ['xlsx', workbook(manySheets(51))],
      ['xlsx', workbook([...manySheets(50), ['Secret', cells('1'), 'hidden']])],
      ['xlsx', workbook([['Long', Array.from({ length: 2_001 }, (_, index) => `<row><c><v>${index % 7}</v></c></row>`).join('')]])],
      ['xlsx', workbook([['Just fits', `${Array.from({ length: 2_000 }, () => '<row><c><v>1</v></c></row>').join('')}<row><c><v></v></c></row>`]])],
      // A sheet the workbook names that the archive does not hold, and links with a part missing.
      ['xlsx', workbook([['Gone', cells('1')], ['Here', cells('2')]], {}, (file) => (file === 'sheet2.xml' ? 'worksheets/nowhere.xml' : `worksheets/${file}`))],
      ['xlsx', workbook([['Kept', cells('1')]], { 'xl/_rels/workbook.xml.rels': '<Relationships><Relationship Id="x"/><Relationship Target="y"/><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>' })],
      // A reference that stands for no character, an empty text, and a paragraph that ends without having begun.
      ['docx', word('<w:p><w:r><w:t>&#x110000;</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t></w:t></w:r><w:r><w:t>x</w:t></w:r></w:p>')],
      ['pptx', zip({ 'ppt/presentation.xml': `<p:presentation ${P}><p:sldIdLst><p:sldId id="1" r:id="r1"/></p:sldIdLst></p:presentation>`, 'ppt/_rels/presentation.xml.rels': rels([{ id: 'r1', target: 'slides/slide1.xml' }]), 'ppt/slides/slide1.xml': slide(shape('body', ['</a:p>', line('x'), '</a:p>'])) })],
      ['pptx', DECK],
      ['pptx', zip({ 'ppt/presentation.xml': '<p:presentation/>' })],
      ['pptx', deckOf(501)],
      ['pptx', deckOf(500)],
    ] as [OfficeFormat, Buffer][]).map(([format, bytes]) => [format, bytes.toString('base64')]),
  },
  'office-samples': {
    call: (format: OfficeFormat, name: keyof typeof samples) => answer(format, Buffer.from(samples[name], 'base64')),
    inputs: [['docx', 'Launch plan.docx'], ['xlsx', 'Weekly orders.xlsx'], ['pptx', 'Kickoff slides.pptx']],
  },
  'office-markdown': {
    call: (blocks: OfficeBlock[], name: string) => [officeMarkdown(blocks, name), officeHtml(blocks, 'docx')],
    inputs: [
      [[], 'a--->b.docx'],
      [[{ kind: 'heading', level: 0, runs: [plain('Two  \nlines')] }, { kind: 'heading', level: 12, runs: [] }], 'h'],
      [[
        { kind: 'paragraph', runs: [plain('first\nsecond')], list: { ordered: false, level: 0 } },
        { kind: 'paragraph', runs: [plain('inner\nmore')], list: { ordered: true, level: 1 } },
        { kind: 'paragraph', runs: [plain('back')], list: { ordered: true, level: 0 } },
        { kind: 'paragraph', runs: [plain('')], list: null },
        { kind: 'notes', text: 'a\n\nb' }, { kind: 'rule' },
        { kind: 'more', unit: 'slides', shown: 1_234, total: 1_234_567 },
        { kind: 'picture', source: 'pictures/a b&"é.png' },
        { kind: 'table', rows: [['h'], ['a\\|b']], headerRow: true, cutAt: 2_000 },
      ], 'l'],
    ],
  },
  'xml-events': {
    call: (xml: string) => [...xmlEvents(xml)].map((event) => (event.type === 'open' ? { ...event, attributes: Object.entries(event.attributes) } : event)),
    inputs: [
      '<?xml version="1.0"?><!-- note --><w:p a="x>y"><w:br/>t<![CDATA[<raw>]]></w:p>',
      '', 'only text &amp; more', '<a', '<a b="', '<!-- open', '<![CDATA[open &amp;', '<![CDATA[]]>x', '<!DOCTYPE x>y', '<?pi', '< a>', '<>x</>', '</ a:b >', '<a/b="1">', '<a b = \'1\' c="&lt;"d=e f=""/>', '<a b="1" b="2" c:b="3"/>', '<a\u00A0b="1"\uFEFFc="2"\u0085d="3">', '<a"b>c">d', '<!---->z', '<!-->z-->w', '<a//>',
    ].map((xml) => [xml]),
  },
  'xml-entities': {
    call: decodeXmlEntities,
    inputs: [
      'a &amp; b &lt;c&gt; &quot;d&quot; &apos;e&apos; &#65;&#x42; &nbsp;', 'none', '&', '&&amp;', '&;', '&#;', '&#x;', '&#X41;', '&#0;', '&#1114111;', '&#1114112;', '&#99999999999999999999;', '&#xD83D;&#xDE00;', '&#xD83D;', '&#55357; &#56832;',
      '&toString;&valueOf;&constructor;&hasOwnProperty;&isPrototypeOf;&propertyIsEnumerable;&toLocaleString;&__proto__;', '&a1;', '&amp', '&AMP;', '&#12a;', '&#x1G;',
    ].map((text) => [text]),
  },
  'column-index': { call: columnIndex, inputs: ['A1', 'Z9', 'AA10', 'aa10', 'A', '1A', '', 'é1', 'XFD1048576'].map((reference) => [reference]) },
};
