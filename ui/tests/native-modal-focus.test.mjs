import test from 'node:test'
import assert from 'node:assert/strict'
import { build } from 'esbuild'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'

const require=createRequire(import.meta.url)
const plugins=require('../../tools/lib/ui-build-plugins.cjs')
const uiRoot=join(dirname(fileURLToPath(import.meta.url)),'..')
const result=await build({
  stdin:{resolveDir:uiRoot,contents:`
    import { mountNative } from './native/components/starter-runtime.js'
    import { h,ref } from 'vue'
    import { NModal } from 'naive-ui/es/modal'
    const show=ref(false)
    const nodes={}
    globalThis.nodes=nodes
    globalThis.show=show
    mountNative({render:()=>h('main',null,[
      h('button',{ref:el=>nodes.open=el,onClick:()=>show.value=true},[h('span','Open')]),
      h(NModal,{show:show.value,'onUpdate:show':value=>show.value=value,preset:'card',title:'Focus'},
        {default:()=>[h('button',{ref:el=>nodes.first=el,tabindex:0},'First'),h('button',{ref:el=>nodes.last=el,tabindex:0},'Last')]})
    ])})
    VLINE.mount(null,'{}')
  `},bundle:true,write:false,format:'cjs',platform:'neutral',target:'es2020',conditions:['require','default'],mainFields:['module','main'],
  define:{'process.env.NODE_ENV':'"production"',__VUE_OPTIONS_API__:'true',__VUE_PROD_DEVTOOLS__:'false'},
  alias:{vue:plugins.NATIVE_VUE,'@css-render/vue3-ssr':plugins.CSSR_NATIVE},nodePaths:[join(uiRoot,'node_modules')],
  plugins:[plugins.nativeVuePlugin,plugins.naiveEsmPlugin],logLevel:'silent',
})
function fixture() {
  const module={exports:{}},sandbox={module,exports:module.exports}
  runInNewContext(result.outputFiles[0].text,sandbox,{timeout:10000})
  sandbox.VLINE.take()
  return sandbox
}
function focus(f,el) {
  const previous=f.document.activeElement
  if(previous===el)return
  if(previous)for(const type of ['blur','focusout'])f.VLINE.input(JSON.stringify({id:previous.__id,type,relatedTargetId:el?.__id}))
  if(el)for(const type of ['focus','focusin'])f.VLINE.input(JSON.stringify({id:el.__id,type,relatedTargetId:previous?.__id}))
}
function requested(f) {
  return f.VLINE.take().split('\x1e').filter(op=>op.startsWith('q\x1f')).map(op=>Number(op.split('\x1f')[1]))
}
function key(f,el,code) {f.VLINE.input(JSON.stringify({id:el.__id,type:'keydown',key:code,code}))}

test('native HTML element identity and childNodes support real focus traversal without turning text into elements',()=>{
  const f=fixture(),el=f.nodes.open
  assert.equal(el instanceof f.HTMLElement,true)
  assert.equal(el instanceof f.Element,true)
  assert.equal(el.nodeName,'BUTTON')
  assert.equal(el.childNodes.length,1)
  assert.equal(el.childNodes[0].tagName,'SPAN')
  assert.equal(el.childNodes[0] instanceof f.Element,true)
  assert.equal(el.tabIndex,0)
  assert.equal(el.parentNode.tabIndex,-1,'a plain container is not in tab order by default')
})

test('real Modal requests its first focusable descendant once and returns focus to the opener on Escape',async()=>{
  const f=fixture()
  focus(f,f.nodes.open)
  f.VLINE.input(JSON.stringify({id:f.nodes.open.__id,type:'click'}))
  await Promise.resolve()
  const requests=requested(f)
  assert.deepEqual(requests,[f.nodes.first.__id],'native traversal stops at an accepted focus request while activeElement remains host-confirmed')
  assert.equal(f.document.activeElement,f.nodes.open)
  focus(f,f.nodes.first)
  assert.deepEqual(requested(f),[],'host confirmation inside the modal must not restart focus traversal')
  key(f,f.nodes.first,'Escape')
  await Promise.resolve()
  assert.equal(f.show.value,false)
  assert.deepEqual(requested(f),[f.nodes.open.__id],'deactivation uses the real prior HTMLElement')
})

test('Modal focus trap redirects confirmed outside focus back inside instead of accepting the background',async()=>{
  const f=fixture()
  focus(f,f.nodes.open)
  f.VLINE.input(JSON.stringify({id:f.nodes.open.__id,type:'click'}))
  await Promise.resolve()
  requested(f)
  focus(f,f.nodes.first)
  requested(f)
  focus(f,f.nodes.open)
  assert.deepEqual(requested(f),[f.nodes.first.__id])
  focus(f,f.nodes.first)
  assert.deepEqual(requested(f),[])
})
