<script setup>
import { ref } from 'vue'
import { AppConfigProvider,appDarkTheme } from '../../../../ui/src/components/native'
import { NSelect } from 'naive-ui/es/select'
import { NDropdown } from 'naive-ui/es/dropdown'
defineProps({dark:Boolean,keyboard:{type:Boolean,default:true}})
const value=ref('alpha')
const menuValue=ref('')
const events=ref([])
const menuShow=ref(false)
const options=[{label:'Alpha',value:'alpha'},{label:'Disabled',value:'disabled',disabled:true},{label:'Bravo',value:'bravo'},{label:'Charlie',value:'charlie'}]
const menuOptions=[{label:'First',key:'first'},{label:'Unavailable',key:'disabled',disabled:true},{label:'Parent',key:'parent',children:[{label:'Child one',key:'child-one'},{label:'Child two',key:'child-two'}]},{label:'Last',key:'last'}]
function selectMenu(key) {menuValue.value=key;events.value.push('menu:'+key)}
globalThis.VLINE.navigationProbe=()=>JSON.stringify({value:value.value,menuValue:menuValue.value,menuShow:menuShow.value,events:[...events.value],active:document.activeElement?.__id??null})
</script>
<template>
  <AppConfigProvider abstract :theme="dark?appDarkTheme:null">
    <main class="navigation-page" :class="{dark}">
      <NSelect class="navigation-select" data-probe="select" v-model:value="value" :keyboard="keyboard" :options="options" @update:value="events.push('select:'+ $event)" />
      <NSelect class="navigation-locked" data-probe="locked" :value="'alpha'" :options="options" disabled />
      <NDropdown v-model:show="menuShow" trigger="click" :keyboard="keyboard" :options="menuOptions" @select="selectMenu">
        <button class="navigation-menu" data-probe="menu" @click="menuShow=true">Open menu</button>
      </NDropdown>
      <p class="navigation-ledger">Selected {{value}} · menu {{menuValue}}</p>
    </main>
  </AppConfigProvider>
</template>
<style scoped>
.navigation-page {position:absolute;inset:0;background:#f0f4f8;color:#20384c;font-family:sans-serif;}
.navigation-page.dark {background:#18181c;color:#e8e8ea;}
.navigation-select {position:absolute;left:40px;top:64px;width:260px;}
.navigation-locked {position:absolute;left:40px;top:352px;width:260px;}
.navigation-menu {position:absolute;left:400px;top:64px;}
.navigation-ledger {position:absolute;left:40px;top:448px;}
</style>
