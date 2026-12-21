import hljs from 'highlight.js/lib/core'
import python from 'highlight.js/lib/languages/python'
import cpp from 'highlight.js/lib/languages/cpp'
import powershell from 'highlight.js/lib/languages/powershell'
import bash from 'highlight.js/lib/languages/bash'
hljs.registerLanguage('cpp',cpp)
hljs.registerLanguage('python',python)
hljs.registerLanguage('powershell',powershell)
hljs.registerLanguage('bash',bash)
hljs.registerLanguage('velo',h=>({
  aliases:['vl','vlh'],
  keywords:{
    keyword:'fn let var const static if elif else match case for in while loop break continue return defer async await spawn yield lambda struct class enum trait impl type self Self super where import from as pub mod try catch raise unsafe ref move and or not is include comptime mut region macro',
    literal:'true false none',
    type:'Int Float String Bool Vec Map Set Option Result i64 f64 i32 u32 f32',
    built_in:'println print scan input input_int input_ints input_float sorted len max min sum'
  },
  contains:[h.HASH_COMMENT_MODE,h.QUOTE_STRING_MODE,h.APOS_STRING_MODE,h.C_NUMBER_MODE,{scope:'meta',begin:/@\w+/},{scope:'title.function',begin:/[a-zA-Z_]\w*(?=\()/}]
}))
export function syntax(code,language){
  if(hljs.getLanguage(language))return hljs.highlight(code,{language}).value
  return code.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;')
}
