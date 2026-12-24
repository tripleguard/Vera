// GHSA-p4f5-76q4-ffq7. Check the installed package, even after an offline npm ci.
function isPatched(version) {
    const match = /^(\d+)\.(\d+)\.(\d+)$/.exec(version)
    if (!match) return false
    const [, major, minor, patch] = match.map(Number)
    return major === 8 && (minor > 3 || patch >= [Infinity, 7, 5, 7][minor])
}

if (require.main === module) {
    let version
    try {
        version = require('../ui/node_modules/vite/package.json').version
    } catch (error) {
        if (error.code !== 'MODULE_NOT_FOUND') throw error
    }
    if (!isPatched(version)) {
        console.error(`Vite ${version ?? 'не установлен'} — запуск dev-сервера остановлен (GHSA-p4f5-76q4-ffq7).`)
        console.error('С доступом к npm выполните: npm --prefix ui run security:update')
        process.exitCode = 1
    }
}

module.exports = { isPatched }
