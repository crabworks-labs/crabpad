<script setup>
import { computed, h, onBeforeUnmount, onMounted, ref } from 'vue'
import { AppButton, AppDropdown } from 'crabpad-ui'

const props = defineProps({
  menus: {
    type: Array,
    default: () => [],
  },
})

const emit = defineEmits(['select', 'openChange'])

const root = ref(null)
const openId = ref(null)
const openedByHover = ref(false)
const CLOSE_GRACE_MS = 260
let closeTimer = null

function cancelClose() {
  if (closeTimer !== null) {
    clearTimeout(closeTimer)
    closeTimer = null
  }
}

function closeMenu() {
  cancelClose()
  openedByHover.value = false
  if (openId.value !== null) {
    openId.value = null
    emit('openChange', null)
  }
}

function scheduleClose() {
  cancelClose()
  closeTimer = setTimeout(() => {
    closeTimer = null
    closeMenu()
  }, CLOSE_GRACE_MS)
}

function open(id) {
  cancelClose()
  if (openId.value !== id) {
    openId.value = id
    emit('openChange', id)
  }
}

function toggle(id) {
  if (openId.value === id) {
    if (openedByHover.value) {
      openedByHover.value = false
      return
    }
    closeMenu()
  } else {
    openedByHover.value = false
    open(id)
  }
}

function hoverOpen(id) {
  if (openId.value !== null && openId.value !== id) {
    openedByHover.value = true
    open(id)
  }
}

function toDropdownOptions(items, prefix) {
  return (items || []).map((entry, idx) => {
    const key = entry.id || `${prefix}:${idx}`
    if (entry.kind === 'separator' || entry.kind === 'sep' || entry.type === 'divider') {
      return { type: 'divider', key }
    }
    const base = {
      key,
      label: entry.label || '',
      shortcut: entry.shortcut || '',
      disabled: !!entry.disabled,
      checked: !!entry.checked,
      entry,
    }
    if ((entry.kind === 'submenu' || Array.isArray(entry.children)) && entry.children?.length) {
      base.children = toDropdownOptions(entry.children, key)
    }
    return base
  })
}

const dropdownOptions = computed(() =>
  props.menus.map(menu => toDropdownOptions(menu.items || menu.entries || [], menu.id)),
)

function renderMenuLabel(option) {
  const children = [h('span', { class: 'cp-menu-label' }, option.label || '')]
  if (option.shortcut) {
    children.push(h('span', { class: 'cp-menu-shortcut' }, option.shortcut))
  }
  return h('span', { class: 'cp-menu-row' }, children)
}

function renderMenuIcon(option) {
  return option.checked ? h('span', { class: 'cp-menu-tick' }, '✓') : null
}

function onMenuSelect(_key, option) {
  const entry = option?.entry
  closeMenu()
  if (!entry || entry.disabled) return
  if (typeof entry.action === 'function') entry.action(entry)
  emit('select', entry)
}

function onDocMousedown(ev) {
  if (root.value && typeof root.value.contains === 'function' && !root.value.contains(ev.target)) {
    closeMenu()
  }
}

function onDocKeydown(ev) {
  if (ev.key === 'Escape' && openId.value !== null) closeMenu()
}

onMounted(() => {
  document.addEventListener?.('mousedown', onDocMousedown)
  document.addEventListener?.('keydown', onDocKeydown)
})

onBeforeUnmount(() => {
  cancelClose()
  document.removeEventListener?.('mousedown', onDocMousedown)
  document.removeEventListener?.('keydown', onDocKeydown)
})

defineExpose({ close: closeMenu, open })
</script>

<template>
  <nav
    ref="root"
    class="cp-menubar"
    @mouseenter="cancelClose"
    @mouseleave="scheduleClose"
  >
    <AppDropdown
      v-for="(menu, index) in menus"
      :key="menu.id"
      :show="openId === menu.id"
      :options="dropdownOptions[index]"
      trigger="click"
      placement="bottom-start"
      :animated="false"
      :to="false"
      :render-label="renderMenuLabel"
      :render-icon="renderMenuIcon"
      :on-select="onMenuSelect"
    >
      <AppButton
        class="cp-menubar-trigger"
        text
        :pressed="openId === menu.id"
        @mousedown.prevent="toggle(menu.id)"
        @mouseenter="hoverOpen(menu.id)"
      >
        {{ menu.label }}
      </AppButton>
    </AppDropdown>
  </nav>
</template>

<style>
.cp-menubar {
  display: flex;
  flex-direction: row;
  align-items: center;
  gap: 2px;
  height: 100%;
  user-select: none;
}

.cp-menubar-trigger {
  height: 26px;
  padding: 0 8px;
  font-size: 13px;
  border-radius: 4px;
  cursor: pointer;
}

.cp-menu-row {
  display: flex;
  flex-direction: row;
  align-items: center;
  justify-content: space-between;
  gap: 24px;
  width: 100%;
}

.cp-menu-label {
  font-size: 13px;
}

.cp-menu-shortcut {
  font-size: 12px;
  opacity: 0.65;
}

.cp-menu-tick {
  font-size: 12px;
}
</style>
