const path = require('path')
const fs = require('fs')
const { createHash } = require('node:crypto')

const NATIVE_VUE = path.join(__dirname, '../vue-native/vue-native.js')
const CSSR_NATIVE = path.join(__dirname, '../vue-native/cssr-native.js')

/** 稳定短 id（compileScript/compileTemplate 的 scope id 与 hmr key 用） */
function hash(str) {
  let h = 5381
  for (let i = 0; i < str.length; i++) h = ((h << 5) + h + str.charCodeAt(i)) >>> 0
  return 'x' + h.toString(36)
}

/** 原生 bundle 的 Vue 运行时闸门：`vue` 一律解析到原生适配层 vue-native.js
 *  （runtime-core + 原生指令）。任何依赖直接 import '@vue/runtime-dom' 都在
 *  构建期失败——runtime-dom 会把 document/window 的真实 DOM 实现拖回包内。 */
function createNativeVuePlugin({ readSource = file => fs.readFileSync(file, 'utf8') } = {}) {
  return {
  name: 'native-vue-guard',
  setup(build) {
    build.onResolve({ filter: /^vdirs(?:\/.*)?$/ }, args => {
      if (args.path !== 'vdirs') return { errors: [{ text: `native bundles only support the vdirs root entry, got ${args.path}` }] }
      return { path: path.join(__dirname, '../vue-native/runtime/overlay-directives.js') }
    })
    build.onResolve({ filter: /^@vue\/runtime-dom($|\/)/ }, (args) => ({
      errors: [
        {
          text: `禁止 ${args.path} 进入原生 bundle：Vue 必须走 vue-native.js（runtime-core + 原生指令）`,
        },
      ],
    }))
    build.onLoad({ filter: /[\\/]node_modules[\\/]vueuc[\\/]es[\\/]binder[\\/]src[\\/]Follower\.js$/ }, (args) => {
      const source = readSource(args.path)
      const anchor = '        const isMountedRef = useIsMounted();'
      const count = source.split(anchor).length - 1
      if (count !== 1) return { errors: [{ text: `native follower geometry anchor mismatch: ${args.path} expected=1 actual=${count}` }] }
      // Browser resize is not an animation clock. Target/container presented
      // bounds have their own frame-coalesced signal; scoped watch owns cleanup.
      const geometry = `        watch([() => VBinder.targetRef, offsetContainerRef, mergedEnabledRef], ([target, container, enabled], previous, onCleanup) => {
            if (!enabled) return;
            const stops = [];
            for (const element of new Set([target, container])) {
                if (typeof element?.__observeNativeGeometry === "function") {
                    stops.push(element.__observeNativeGeometry(syncPosition));
                }
            }
            onCleanup(() => { for (const stop of stops) stop(); });
        }, { flush: "post" });\n` + anchor
      return { contents: source.replace(anchor, geometry), loader: 'js', resolveDir: path.dirname(args.path) }
    })
    build.onLoad({ filter: /[\\/]node_modules[\\/]vueuc[\\/]es[\\/]focus-trap[\\/]src[\\/]utils\.js$/ }, (args) => {
      const source=readSource(args.path)
      const anchor='    return document.activeElement === element;'
      const count=source.split(anchor).length-1
      if(count!==1)return {errors:[{text:`native focus acknowledgement anchor mismatch: ${args.path} expected=1 actual=${count}`}]}
      // A request is not activeElement. Traversal may stop at an accepted native
      // request, while the later Rust focus/relatedTarget events remain authority.
      return {contents:source.replace(anchor,'    return document.activeElement === element || globalThis.__vlinePendingFocus === element;'),loader:'js',resolveDir:path.dirname(args.path)}
    })
    build.onLoad({ filter: /[\\/]node_modules[\\/]naive-ui[\\/]es[\\/]radio[\\/]src[\\/]Radio\.mjs$/ }, (args) => {
      const source = readSource(args.path)
      const anchor = '      }, null, 2), createElementVNode("input", {'
      const count = source.split(anchor).length - 1
      if (count !== 1) {
        return { errors: [{ text: `native radio decoration anchor mismatch: ${args.path} decorations=${count} expected=1` }] }
      }
      return {
        contents: source.replace(anchor, `      }, [createElementVNode("span", {
        class: mergedClsPrefix + "-radio__dot-inner",
        "aria-hidden": "true"
      })], 2), createElementVNode("input", {`),
        loader: 'js', resolveDir: path.dirname(args.path),
      }
    })
    // 原生消息子树卸载不能依赖整个 runtime dispose；依赖升级时锚点漂移必须拒编。
    build.onLoad({ filter: /[\\/]node_modules[\\/]naive-ui[\\/]es[\\/]message[\\/]src[\\/]MessageEnvironment\.mjs$/ }, (args) => {
      const source = readSource(args.path)
      const imports = 'import { createBlock, defineComponent, onMounted, openBlock, ref } from "vue";'
      const timer = '    let timerId = null;'
      const close = '      if (onClose) onClose();'
      const anchors = [imports, timer, close].map((anchor) => source.split(anchor).length - 1)
      if (anchors.some((count) => count !== 1)) {
        return { errors: [{ text: `native message cleanup anchor mismatch: ${args.path} imports=${anchors[0]} timer=${anchors[1]} close=${anchors[2]} expected=1/1/1` }] }
      }
      const cleanup = `${timer}\n    const nativeInstance = getCurrentInstance();\n    onBeforeUnmount(() => {\n      if (timerId !== null) window.clearTimeout(timerId);\n      timerId = null;\n    });`
      return {
        contents: source.replace(imports, imports.replace('onMounted,', 'getCurrentInstance, handleError, ErrorCodes, onBeforeUnmount, onMounted,')).replace(timer, cleanup)
          .replace(close, '      if (onClose) {\n        const result = onClose();\n        if (result && typeof result.then === "function") Promise.resolve(result).catch(error => handleError(error, nativeInstance, ErrorCodes.COMPONENT_EVENT_HANDLER));\n      }'),
        loader: 'js',
        resolveDir: path.dirname(args.path),
      }
    })
    build.onLoad({ filter: /[\\/]node_modules[\\/]naive-ui[\\/]es[\\/]message[\\/]src[\\/]MessageProvider\.mjs$/ }, (args) => {
      const source = readSource(args.path)
      const anchor = `        ref: inst => {
          if (inst) this.messageRefs[message.key] = inst;
        },`
      const count = source.split(anchor).length - 1
      if (count !== 1) {
        return { errors: [{ text: `native message reference anchor mismatch: ${args.path} references=${count} expected=1` }] }
      }
      return {
        contents: source.replace(anchor, anchor.replace('= inst;', '= inst;else delete this.messageRefs[message.key];')),
        loader: 'js', resolveDir: path.dirname(args.path),
      }
    })
    build.onLoad({ filter: /[\\/]node_modules[\\/]naive-ui[\\/]es[\\/]notification[\\/]src[\\/]NotificationEnvironment\.mjs$/ }, (args) => {
      const source = readSource(args.path)
      const imports = 'import { Transition, createBlock, defineComponent, inject, mergeProps, nextTick, onMounted, openBlock, ref } from "vue";'
      const timer = '    let timerId = null;'
      const beforeEnter = `    function handleBeforeEnter(el) {
      wipTransitionCountRef.value++;
      nextTick(() => {
        el.style.height = \`\${el.offsetHeight}px\`;
        el.style.maxHeight = "0";
        el.style.transition = "none";
        el.offsetHeight;
        el.style.transition = "";
        el.style.maxHeight = el.style.height;
      });
    }`
      const leaveTarget = `      el.style.maxHeight = "0";
      el.offsetHeight;`
      const closePromise = `      if (onClose) Promise.resolve(onClose()).then(feedback => {
        if (feedback === false) return;
        hide();
      });else hide();`
      const phases = ['    function hide() {', '    function handleAfterEnter(el) {', '    function handleBeforeLeave(el) {', '    function handleAfterLeave() {']
      const anchors = [imports, timer, beforeEnter, leaveTarget, closePromise, ...phases].map(anchor => source.split(anchor).length - 1)
      if (anchors.some(count => count !== 1)) {
        return { errors: [{ text: `native notification cleanup anchor mismatch: ${args.path} imports=${anchors[0]} timer=${anchors[1]} measurement=${anchors[2]} leave=${anchors[3]} close=${anchors[4]} phases=${anchors.slice(5).join('/')} expected=${anchors.map(() => 1).join('/')}` }] }
      }
      const cleanup = `${timer}
    const nativeInstance = getCurrentInstance();
    let stopMeasurement = null;
    function clearMeasurement() {
      if (stopMeasurement) stopMeasurement();
      stopMeasurement = null;
    }
    onBeforeUnmount(() => {
      clearMeasurement();
      if (timerId !== null) window.clearTimeout(timerId);
      timerId = null;
    });`
      // 原生几何由布局帧回传；nextTick 不能代替浏览器同步 reflow。
      const measurement = `    function handleBeforeEnter(el) {
      wipTransitionCountRef.value++;
      clearMeasurement();
      let height = null;
      stopMeasurement = el.__observeNativeFrame(frame => {
        if (!Array.isArray(frame.box) || frame.box.length !== 4 || !frame.box.every(Number.isFinite)) return;
        if (height === null) {
          height = el.offsetHeight;
          el.style.transition = "none";
          el.style.height = \`\${height}px\`;
          el.style.maxHeight = "0";
        } else {
          clearMeasurement();
          el.style.transition = "";
          el.style.maxHeight = \`\${height}px\`;
        }
      });
    }`
      const leave = `      stopMeasurement = el.__observeNativeFrame(() => {
        clearMeasurement();
        el.style.maxHeight = "0";
      });`
      const close = `      if (onClose) Promise.resolve(onClose()).then(feedback => {
        if (feedback === false || nativeInstance.isUnmounted) return;
        hide();
      }).catch(error => handleError(error, nativeInstance, ErrorCodes.COMPONENT_EVENT_HANDLER));else hide();`
      let contents = source.replace(imports, imports.replace('nextTick, ', '').replace('onMounted,', 'ErrorCodes, getCurrentInstance, handleError, onBeforeUnmount, onMounted,'))
        .replace(timer, cleanup).replace(beforeEnter, measurement).replace(leaveTarget, leave).replace(closePromise, close)
      for (const phase of phases) contents = contents.replace(phase, `${phase}\n      clearMeasurement();`)
      return { contents, loader: 'js', resolveDir: path.dirname(args.path) }
    })
    build.onLoad({ filter: /[\\/]node_modules[\\/]naive-ui[\\/]es[\\/]_internal[\\/]fade-in-expand-transition[\\/]src[\\/]FadeInExpandTransition\.mjs$/ }, (args) => {
      const source = readSource(args.path)
      const imports = 'import { Transition, TransitionGroup, defineComponent, h } from "vue";'
      const beforeLeave = `    function handleBeforeLeave(el) {
      if (props.width) el.style.maxWidth = \`\${el.offsetWidth}px\`;else el.style.maxHeight = \`\${el.offsetHeight}px\`;
      el.offsetWidth;
    }`
      const leave = `    function handleLeave(el) {
      if (props.width) el.style.maxWidth = "0";else el.style.maxHeight = "0";
      el.offsetWidth;
      const {
        onLeave
      } = props;
      if (onLeave) onLeave();
    }`
      const enter = `    function handleEnter(el) {
      el.style.transition = "none";
      if (props.width) {
        const memorizedWidth = el.offsetWidth;
        el.style.maxWidth = "0";
        el.offsetWidth;
        el.style.transition = "";
        el.style.maxWidth = \`\${memorizedWidth}px\`;
      } else if (props.reverse) {
        el.style.maxHeight = \`\${el.offsetHeight}px\`;
        el.offsetHeight;
        el.style.transition = "";
        el.style.maxHeight = "0";
      } else {
        const memorizedHeight = el.offsetHeight;
        el.style.maxHeight = "0";
        el.offsetWidth;
        el.style.transition = "";
        el.style.maxHeight = \`\${memorizedHeight}px\`;
      }
      el.offsetWidth;
    }`
      const phases = ['    function handleAfterLeave(el) {', '    function handleAfterEnter(el) {']
      const hooks = '        onEnter: handleEnter,'
      const anchors = [imports, beforeLeave, leave, enter, ...phases, hooks].map(anchor => source.split(anchor).length - 1)
      if (anchors.some(count => count !== 1)) {
        return { errors: [{ text: `native fade layout anchor mismatch: ${args.path} counts=${anchors.join('/')} expected=${anchors.map(() => 1).join('/')}` }] }
      }
      // 同一个Group可同时展开多个节点；测量及取消按元素持有，不共享一次性回调。
      const measuredLeave = `    const pending = new Map();
    function clearExpansion(el, restore = true) {
      const state = pending.get(el);
      if (!state) return;
      state.stop?.();
      el.removeAttribute("__nativeLayoutPending");
      if (el.style.transition === "none") el.style.transition = state.transition;
      if (restore && el.style[state.property] === state.written) el.style[state.property] = state.original;
      pending.delete(el);
    }
    onBeforeUnmount(() => {
      for (const el of [...pending.keys()]) clearExpansion(el);
    });
    function beginExpansion(el) {
      clearExpansion(el);
      const property = props.width ? "maxWidth" : "maxHeight";
      const state = { property, original: el.style[property] || "", transition: el.style.transition || "" };
      pending.set(el, state);
      el.setAttribute("__nativeLayoutPending", "fade");
      return state;
    }
    function observeExpansion(el, state, advance) {
      state.stop = el.__observeNativeFrame(frame => {
        if (!Array.isArray(frame.box) || frame.box.length !== 4 || !frame.box.every(Number.isFinite)
          || frame.box[2] < 0 || frame.box[3] < 0 || pending.get(el) !== state) return;
        if (advance()) {
          state.stop();
          state.stop = null;
          el.removeAttribute("__nativeLayoutPending");
        }
      });
    }
    function writeLimit(el, state, value) {
      state.written = value;
      el.style[state.property] = value;
    }
    function handleBeforeLeave(el) {
      const state = beginExpansion(el);
      writeLimit(el, state, \`\${props.width ? el.offsetWidth : el.offsetHeight}px\`);
    }`
      const measuredEnter = `    function handleEnter(el) {
      const state = beginExpansion(el);
      let size = null;
      let seeded = false;
      observeExpansion(el, state, () => {
        if (size === null) {
          size = props.width ? el.offsetWidth : el.offsetHeight;
          el.style.transition = "none";
          writeLimit(el, state, props.reverse && !props.width ? \`\${size}px\` : "0");
        } else if (!seeded) {
          if (el.style.transition === "none") el.style.transition = state.transition;
          writeLimit(el, state, props.reverse && !props.width ? "0" : \`\${size}px\`);
          seeded = true;
        } else return true;
        return false;
      });
    }`
      const measuredTarget = `    function handleLeave(el) {
      const state = pending.get(el);
      let seeded = false;
      observeExpansion(el, state, () => {
        if (seeded) return true;
        writeLimit(el, state, "0");
        seeded = true;
        return false;
      });
      const { onLeave } = props;
      if (onLeave) onLeave();
    }`
      let contents = source.replace(imports, imports.replace('defineComponent,', 'onBeforeUnmount, defineComponent,'))
        .replace(beforeLeave, measuredLeave).replace(enter, measuredEnter).replace(leave, measuredTarget)
        .replace(hooks, '        onEnterCancelled: clearExpansion,\n        onLeaveCancelled: clearExpansion,\n' + hooks)
      for (const phase of phases) contents = contents.replace(phase, `${phase}\n      clearExpansion(el, false);`)
      return { contents, loader: 'js', resolveDir: path.dirname(args.path) }
    })
  },
  }
}
const nativeVuePlugin = createNativeVuePlugin()

// Browser CSS is opt-in: native bundles must never acquire DOM style mounting.
// Bind dependency resolution once per project. Plugin callbacks share this compiler instance.
class NativeUiCompiler {
  constructor(nodeModules) {
    const { parse, compileScript, compileTemplate, compileStyle } = require(
      path.join(nodeModules, '@vue', 'compiler-sfc'),
    )
    const NAIVE_ES_DIR = path.join(nodeModules, 'naive-ui', 'es')
    function loadSfcModule(file, source, { browserStyles = false, nativeDev = false } = {}) {
      const { descriptor, errors } = parse(source, { filename: file })
      if (errors.length) return { errors: errors.map((e) => ({ text: String(e.message || e) })) }
      const rel = './' + path.basename(file)
      const glue = [
        `import script from ${JSON.stringify(rel + '?vue&type=script')}`,
        `import { render } from ${JSON.stringify(rel + '?vue&type=template')}`,
        ...(browserStyles ? descriptor.styles.map((_, index) =>
          `import ${JSON.stringify(rel + '?vue&type=style&index=' + index)}`) : []),
        'script.render = render',
        ...(descriptor.styles.some(style => style.scoped) ? [`script.__scopeId = ${JSON.stringify('data-v-' + hash(file))}`] : []),
        `script.__file = ${JSON.stringify(path.basename(file))}`,
        ...(nativeDev ? [
          `script.__hmrId = ${JSON.stringify(hash(file))}`,
          `globalThis.__VUE_HMR_RUNTIME__.createRecord(script.__hmrId, script)`,
          `;(globalThis.__crabpadDevComponents ||= new Map()).set(script.__hmrId, script)`,
        ] : []),
        'export default script',
      ].join('\n')
      return { contents: glue, loader: 'js', resolveDir: path.dirname(file) }
    }

    function loadSfcStyle(file, source, index) {
      const { descriptor, errors } = parse(source, { filename: file })
      if (errors.length) return { errors: errors.map((e) => ({ text: String(e.message || e) })) }
      const block = descriptor.styles[index]
      if (!block) return { errors: [{ text: `${file}: missing SFC style block ${index}` }] }
      if (block.module || block.src || (block.lang && block.lang !== 'css')) {
        return { errors: [{ text: `${file}: unsupported SFC style block ${index} (inline CSS required)` }] }
      }
      const result = compileStyle({ source: block.content, filename: file, id: 'data-v-' + hash(file), scoped: !!block.scoped })
      if (result.errors.length) return { errors: result.errors.map(error => ({ text: `${file}: ${error.message || error}` })) }
      const locations = []
      result.rawResult.root.walkDecls(declaration => {
        const start = declaration.source?.start
        if (!start) return
        const parent = declaration.parent
        let selector = parent?.selector || ''
        for (let node = parent?.parent; node; node = node.parent) {
          if (node.type === 'atrule' && node.name === 'keyframes') selector = `@keyframes ${node.params} ${selector}`
        }
        locations.push({
          file, selector, property: declaration.prop, value: declaration.value,
          important: !!declaration.important,
          line: block.loc.start.line + start.line - 1,
          column: start.column + (start.line === 1 ? block.loc.start.column - 1 : 0),
        })
      })
      return { contents: result.code, locations, loader: 'css', resolveDir: path.dirname(file) }
    }

    function createVueSfcPlugin({ browserStyles = false, sourceSeal, nativeDev = false, readSource: providedSource } = {}) {
      // 仅 native 布局夹具启用；普通组件与 browser 默认链路完全不带私有封印。
      const sealedFile = sourceSeal && !browserStyles ? path.resolve(sourceSeal) : null
      const sealedSources = new Map()
      const readSource = (file) => {
        if (file !== sealedFile) return providedSource ? providedSource(file) : fs.readFileSync(file, 'utf8')
        if (!sealedSources.has(file)) sealedSources.set(file, providedSource ? Buffer.from(providedSource(file), 'utf8') : fs.readFileSync(file))
        return sealedSources.get(file).toString('utf8')
      }
      return {
      name: 'vue-sfc',
      setup(build) {
        build.onStart(() => sealedSources.clear())
        // esbuild 的 onLoad path 不含 query（query 只在 onResolve 可见）——
        // 用 namespace 分流 script/template 虚拟模块（官方推荐手法）
        build.onResolve({ filter: /\.vue\?vue&type=(script|template)$/ }, (args) => {
          const ns = args.path.includes('type=script') ? 'vue-script' : 'vue-template'
          // 绝对化（namespace 内 onLoad 拿不到 resolveDir）
          return { path: path.resolve(args.resolveDir, args.path), namespace: ns }
        })

        if (browserStyles) {
          build.onResolve({ filter: /\.vue\?vue&type=style&index=\d+$/ }, (args) => ({
            path: path.resolve(args.resolveDir, args.path), namespace: 'vue-style',
          }))
          build.onLoad({ filter: /.*/, namespace: 'vue-style' }, (args) => {
            const [file, query] = args.path.split('?')
            const result = loadSfcStyle(file, readSource(file), Number(new URLSearchParams(query).get('index')))
            if (result.errors) return { errors: result.errors }
            return { contents: result.contents, loader: result.loader, resolveDir: result.resolveDir }
          })
        }

        const parseSfc = (p, resolveDir) => {
          const rel = p.split('?')[0]
          const file = path.isAbsolute(rel) ? rel : path.resolve(resolveDir || '.', rel)
          const source = readSource(file)
          const { descriptor, errors } = parse(source, { filename: file })
          if (errors.length) {
            return { errors: errors.map((e) => ({ text: String(e.message || e) })) }
          }
          return { file, descriptor, id: hash(file) }
        }

        build.onLoad({ filter: /\.vue\?.*$/, namespace: 'vue-script' }, (args) => {
          const r = parseSfc(args.path, args.resolveDir)
          if (r.errors) return { errors: r.errors }
          if (!r.descriptor.script && !r.descriptor.scriptSetup) {
            return { contents: 'export default {}', loader: 'js', resolveDir: path.dirname(r.file) }
          }
          const sc = compileScript(r.descriptor, { id: r.id })
          return { contents: sc.content, loader: 'ts', resolveDir: path.dirname(r.file) }
        })

        build.onLoad({ filter: /\.vue\?.*$/, namespace: 'vue-template' }, (args) => {
          const r = parseSfc(args.path, args.resolveDir)
          if (r.errors) return { errors: r.errors }
          if (!r.descriptor.template) {
            return {
              contents: 'export function render() { return null }',
              loader: 'js',
              resolveDir: path.dirname(r.file),
            }
          }
          // bindingMetadata：模板变量绑定判定（script setup 的 import 变量必须
          // 经 compileScript.bindings 告知编译器，否则按 _ctx 查找 → undefined）
          const sc = r.descriptor.script || r.descriptor.scriptSetup
            ? compileScript(r.descriptor, { id: r.id })
            : null
          const tr = compileTemplate({
            source: r.descriptor.template.content,
            filename: r.file,
            id: r.id,
            scoped: r.descriptor.styles.some(style => style.scoped),
            isProd: !nativeDev,
            compilerOptions: {
              mode: 'module',
              bindingMetadata: sc?.bindings,
              // Built-ins import `vue`; native aliases that import to runtime-core
              // plus native Transition, so direct imports and SFCs share one path.
            },
          })
          if (tr.errors.length) {
            return { errors: tr.errors.map((e) => ({ text: String(e.message || e) })) }
          }
          return { contents: tr.code, loader: 'ts', resolveDir: path.dirname(r.file) }
        })

        // 主模块：粘合 script default + template render（vite 官方同构）
        build.onLoad({ filter: /\.vue$/ }, (args) => {
          const result = loadSfcModule(args.path, readSource(args.path), { browserStyles, nativeDev })
          if (args.path === sealedFile && !result.errors) {
            // hash、script、template 均消费本次 build 首次读取的同一份 Buffer。
            const digest = createHash('sha256').update(sealedSources.get(args.path)).digest('hex')
            result.contents += `\nObject.defineProperty(script, '__crabpadLayoutSourceHash', { value: ${JSON.stringify(digest)} })`
          }
          return result
        })
      },
      }
    }
    const vueSfcPlugin = createVueSfcPlugin()

    /**
     * naive-ui 组件级 ESM 解析：包内 main 是 CJS（lib/index.js），在 conditions
     * ['require','default'] 下会把全套组件（含 highlight.js/date-fns）拖进包；
     * 包根 es/index.mjs 又会拉进 discrete（依赖 runtime-dom 的 createApp）。
     * 故只允许 `naive-ui/es/**` 深路径，映射到 .mjs 文件后按 named export 做
     * tree-shaking（naive-ui package.json sideEffects:false）。
     *
     * 解析顺序：`<p>.mjs`（单文件模块，如 es/themes/dark）→ `<p>/index.mjs`；
     * 目录与同名文件都存在时（如 es/theme 目录 + 无同名文件）以 index 为准——
     * 先试文件再试目录，两者都不存在则报错让 esbuild 显式失败。
     */
    const naiveEsmPlugin = {
      name: 'naive-esm',
      setup(build) {
        build.onResolve({ filter: /^naive-ui\/es\/[a-z][a-z/-]*$/ }, (args) => {
          const rel = args.path.slice('naive-ui/es/'.length)
          const base = path.join(NAIVE_ES_DIR, rel)
          if (fs.existsSync(base + '.mjs')) return { path: base + '.mjs' }
          return { path: path.join(base, 'index.mjs') }
        })
      },
    }

    /**
     * R1-D 血训：真实模板含 TypeScript 语法（`as` 断言、非空 `!`），模板产物必须走
     * ts loader——用默认的 js loader 会报 "Unexpected !"。本插件覆盖
     * vue-template namespace 的 loader 为 ts（与主 vueSfcPlugin 同 namespace，
     * 后注册者优先）。
     */
    const templateTsPlugin = {
      name: 'vue-template-ts',
      setup(build) {
        build.onLoad({ filter: /.*/, namespace: 'vue-template' }, (args) => {
          const file = args.path.split('?')[0]
          const source = fs.readFileSync(file, 'utf8')
          const { descriptor } = parse(source, { filename: file })
          if (!descriptor.template) {
            return { contents: 'export function render() { return null }', loader: 'ts', resolveDir: path.dirname(file) }
          }
          const id = hash(file)
          const sc = descriptor.script || descriptor.scriptSetup ? compileScript(descriptor, { id }) : null
          const tr = compileTemplate({
            source: descriptor.template.content,
            filename: file,
            id,
            isProd: true,
            compilerOptions: { mode: 'module', bindingMetadata: sc?.bindings },
          })
          if (tr.errors.length) return { errors: tr.errors.map((e) => ({ text: String(e.message || e) })) }
          return { contents: tr.code, loader: 'ts', resolveDir: path.dirname(file) }
        })
      },
    }
    Object.assign(this, {
      NATIVE_VUE, CSSR_NATIVE, NAIVE_ES_DIR, hash, createNativeVuePlugin, nativeVuePlugin,
      createVueSfcPlugin, vueSfcPlugin, naiveEsmPlugin, templateTsPlugin, loadSfcModule, loadSfcStyle,
    })
  }
}

module.exports = { NativeUiCompiler, hash, createNativeVuePlugin }
