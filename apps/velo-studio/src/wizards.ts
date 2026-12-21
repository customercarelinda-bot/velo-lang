import { createElement, type IconNode, Box, Castle, FileCode2, FlaskConical, Globe, Monitor, Swords } from "lucide"
import "./wizards.css"

type Choice = [string, string, IconNode, string]
const projects: Choice[] = [
  ["action", "2D 动作", Swords, "冲刺、避障与拾取"],
  ["tower", "2D 塔防", Castle, "建塔、升级与波次"],
  ["game3d", "3D 探索", Box, "光照与第一人称漫游"],
  ["script", "常规脚本", FileCode2, "基础工程与打印示例"],
  ["contest", "算法题", FlaskConical, "标准输入与两数求和"],
]
const packages: Choice[] = [
  ["desktop", "桌面 .exe", Monitor, "单个 Windows 可执行文件，输出到 dist/desktop/"],
  ["itch-web", "网页 .zip", Globe, "HTML5 与 WebAssembly，生成可直接上传到 itch.io 的 dist/*.zip"],
]

function select(dialog: HTMLDialogElement, items: Choice[], selected: string, onChange?: (value: string) => void) {
  const container = dialog.querySelector("fieldset")!
  container.replaceChildren()
  for (const [value, title, icon, subtitle] of items) {
    const button = document.createElement("label")
    if (onChange) button.dataset.template = value
    else button.dataset.preset = value
    const input = document.createElement("input")
    input.type = "radio"
    input.name = "choice"
    input.value = value
    input.checked = selected === value
    input.onchange = () => onChange?.(value)
    const caption = document.createElement("strong")
    caption.textContent = title
    const note = document.createElement("span")
    note.textContent = subtitle
    button.append(input, createElement(icon, { width: "23", height: "23", "aria-hidden": "true" }), caption, note)
    container.append(button)
  }
  dialog.returnValue = ""
  dialog.querySelector<HTMLButtonElement>("button[type=button]")!.onclick = () => dialog.close()
  dialog.showModal()
  return new Promise<string | undefined>(resolve => {
    dialog.addEventListener("close", () => {
      resolve(dialog.returnValue === "ok" ? dialog.querySelector<HTMLInputElement>("input:checked")?.value : undefined)
    }, { once: true })
  })
}

export async function projectWizard() {
  const dialog = document.querySelector<HTMLDialogElement>("#projectWizard")!
  const name = dialog.querySelector<HTMLInputElement>("#projectName")!
  let automatic = true
  name.value = "my_action"
  name.oninput = () => { automatic = !name.value }
  const template = await select(dialog, projects, "action", value => {
    if (automatic) name.value = "my_" + value
  })
  if (template) return { name: name.value, template }
}

export function bundleWizard(path: string, preset: "desktop" | "itch-web" = "desktop") {
  const dialog = document.querySelector<HTMLDialogElement>("#bundleWizard")!
  dialog.querySelector("code")!.textContent = path
  return select(dialog, packages, preset)
}
