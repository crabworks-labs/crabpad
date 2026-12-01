'use strict'

module.exports = {
  entry: 'crabpad.js',
  build: {
    maxRunMinutes: 10,
    minFreeMemoryMb: 4096,
    // Concurrency (cargoJobs / rustTestThreads / nodeTestWorkers) is derived from this machine's
    // RAM and cores when left unset; set a key here to pin it. The memory reserve above stays the guard.
  },
}
