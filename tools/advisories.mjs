// Compares what the Windows programs are made of with GitHub's list of known
// security problems, and fails if one is on it. Needs `gh`, signed in.
//
//   node tools/advisories.mjs
import { execFileSync, execSync } from 'node:child_process'

const run = (program, args) => execFileSync(program, args, { encoding: 'utf8', maxBuffer: 1 << 28 })

/** The number parts of a version, without what follows a - or +. */
const parts = (v) => v.split(/[-+]/)[0].split('.').map(Number)
const compare = (a, b) => {
  const [x, y] = [parts(a), parts(b)]
  for (let i = 0; i < 3; i++) if ((x[i] || 0) !== (y[i] || 0)) return (x[i] || 0) - (y[i] || 0)
  return 0
}
const TESTS = { '<': (d) => d < 0, '<=': (d) => d <= 0, '>': (d) => d > 0, '>=': (d) => d >= 0, '=': (d) => d === 0 }
/** Whether `version` is in a range as GitHub writes them: ">= 1.0, < 1.2.3". */
const within = (version, range) =>
  range.split(',').every((one) => {
    const [, op, bound] = one.trim().match(/^(<=|>=|<|>|=)\s*(\S+)$/) ?? []
    if (!op) throw new Error(`a range this doesn't read: ${range}`)
    return TESTS[op](compare(version, bound))
  })

// Only what a Windows build takes: the lock file has Linux's and the Mac's too.
const have = new Map()
for (const line of run('cargo', ['tree', '--workspace', '--locked', '--target', 'x86_64-pc-windows-msvc', '-e', 'normal,build', '--prefix', 'none', '--format', '{p}']).split('\n')) {
  const [, name, version] = line.match(/^(\S+) v(\S+)/) ?? []
  if (name) have.set(name, (have.get(name) ?? new Set()).add(version))
}

let known = 0
const found = []
for (let after = null; ; ) {
  const query = `query($after: String) { securityVulnerabilities(ecosystem: RUST, first: 100, after: $after) {
    pageInfo { hasNextPage endCursor }
    nodes { package { name } vulnerableVersionRange severity firstPatchedVersion { identifier } advisory { ghsaId summary withdrawnAt } } } }`
  const page = JSON.parse(run('gh', ['api', 'graphql', '-f', `query=${query}`, ...(after ? ['-f', `after=${after}`] : [])])).data.securityVulnerabilities
  for (const one of page.nodes) {
    known++
    if (one.advisory.withdrawnAt) continue
    for (const version of have.get(one.package.name) ?? [])
      if (within(version, one.vulnerableVersionRange))
        found.push(`${one.severity} ${one.package.name} ${version} (fixed in ${one.firstPatchedVersion?.identifier ?? 'none yet'}): ${one.advisory.summary} ${one.advisory.ghsaId}`)
  }
  if (!page.pageInfo.hasNextPage) break
  after = page.pageInfo.endCursor
}
if (have.size < 100 || known < 1000) throw new Error(`too little to go by: ${have.size} packages, ${known} known problems`)
console.log(`${have.size} packages against ${known} known problems: ${found.length} found`)
for (const line of found) console.log(line)

// What the settings window ships from npm; its build tools never leave the PC they run on.
execSync('npm audit --omit=dev', { cwd: 'apps/settings', stdio: 'inherit' })
process.exitCode = found.length ? 1 : 0
