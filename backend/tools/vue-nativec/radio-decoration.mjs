// The native DOM has no generic generated-content tree. This one upstream
// decoration is lowered at build time; the browser channel keeps its original CSS.
export function lowerRadioDecoration(name, css) {
  if (name !== 'radio') return { css, count: 0 }
  const before = /(?<owner>\.n-radio__dot(?:\.n-radio__dot--checked)?)::before/g
  const matches = [...css.matchAll(before)]
  if (matches.length !== 3
    || matches.filter(match => match.groups.owner === '.n-radio__dot').length !== 2
    || matches.filter(match => match.groups.owner === '.n-radio__dot.n-radio__dot--checked').length !== 1) {
    throw new Error(`radio decoration style anchor mismatch: before=${matches.length} expected=3`)
  }
  return { css: css.replace(before, '$<owner> > .n-radio__dot-inner'), count: matches.length }
}
