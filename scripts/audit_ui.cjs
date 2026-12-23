// Developer audit: use the project's existing compiler/parser, never run the app.
const fs = require('node:fs');
const path = require('node:path');
const ts = require('../ui/node_modules/typescript');
const postcss = require('../ui/node_modules/postcss');
const root = path.resolve(__dirname, '..');
const files = [];
function scan(directory) {
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const filename = path.join(directory, entry.name);
    if (entry.isDirectory()) scan(filename);
    else if (/\.[cm]?[jt]sx?$/.test(entry.name)) files.push(filename);
  }
}
scan(path.join(root, 'ui/src'));
for (const name of fs.readdirSync(path.join(root, 'ui'))) {
  if (/\.[cm]?[jt]s$/.test(name)) files.push(path.join(root, 'ui', name));
}
const program = ts.createProgram(files, {
  allowJs: true, checkJs: true, noEmit: true, noUnusedLocals: true,
  noUnusedParameters: true, allowUnreachableCode: false, skipLibCheck: true,
  target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.ReactJSX,
  module: ts.ModuleKind.NodeNext, moduleResolution: ts.ModuleResolutionKind.NodeNext,
});
const unused = ts.getPreEmitDiagnostics(program)
  .filter(d => [6133, 6138, 6192, 6196, 7027].includes(d.code))
  .map(d => ({ file: path.relative(root, d.file.fileName),
    line: d.file.getLineAndCharacterOfPosition(d.start).line + 1,
    message: ts.flattenDiagnosticMessageText(d.messageText, ' ') }));
const source = files.map(filename => fs.readFileSync(filename, 'utf8')).join('\n');
const classes = new Map();
postcss.parse(fs.readFileSync(path.join(root, 'ui/src/index.css'), 'utf8')).walkRules(rule => {
  for (const [, name] of rule.selector.matchAll(/\.([a-zA-Z][\w-]*)/g)) {
    if (!source.includes(name)) classes.set(name, rule.source.start.line);
  }
});
const dependencies = Object.keys(require('../ui/package.json').dependencies);
const imports = new Set();
for (const filename of files) {
  const tree = program.getSourceFile(filename);
  const walk = node => {
    if (ts.isImportDeclaration(node) && ts.isStringLiteral(node.moduleSpecifier)) imports.add(node.moduleSpecifier.text);
    if (ts.isCallExpression(node) && node.arguments.length && ts.isStringLiteral(node.arguments[0])
        && (['require', 'require.resolve'].includes(node.expression.getText(tree)) || node.expression.kind === ts.SyntaxKind.ImportKeyword)) {
      imports.add(node.arguments[0].text);
    }
    ts.forEachChild(node, walk);
  };
  walk(tree);
}
console.log(JSON.stringify({ files: files.length, unused_declaration_candidates: unused,
  css_class_candidates: [...classes].map(([name, line]) => ({ name, line,
    dynamic_or_library: name.startsWith('role-') || name.startsWith('xterm-') })),
  unused_dependency_candidates: dependencies.filter(dep => ![...imports].some(name => name === dep || name.startsWith(dep + '/'))),
}, null, 2));
