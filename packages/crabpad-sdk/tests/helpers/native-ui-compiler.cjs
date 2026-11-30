'use strict'
const path = require('node:path')
const { NativeUiCompiler } = require('../../build/ui-build-plugins.cjs')

module.exports = new NativeUiCompiler(path.resolve(__dirname, '../../../../ui/node_modules'))
