(function(){const t=document.createElement("link").relList;if(t&&t.supports&&t.supports("modulepreload"))return;for(const i of document.querySelectorAll('link[rel="modulepreload"]'))s(i);new MutationObserver(i=>{for(const o of i)if(o.type==="childList")for(const r of o.addedNodes)r.tagName==="LINK"&&r.rel==="modulepreload"&&s(r)}).observe(document,{childList:!0,subtree:!0});function n(i){const o={};return i.integrity&&(o.integrity=i.integrity),i.referrerPolicy&&(o.referrerPolicy=i.referrerPolicy),i.crossOrigin==="use-credentials"?o.credentials="include":i.crossOrigin==="anonymous"?o.credentials="omit":o.credentials="same-origin",o}function s(i){if(i.ep)return;i.ep=!0;const o=n(i);fetch(i.href,o)}})();function We(e,t){let n,s,i,o;try{n=x(e,c.__wbindgen_malloc),s=h,i=x(t,c.__wbindgen_malloc),o=h}catch(u){throw i&&c.__wbindgen_free(i,o*1,1),n&&c.__wbindgen_free(n,s*1,1),u}const r=c.apply_patch(n,s,i,o);if(r[3])throw w(r[2]);var l=I(r[0],r[1]).slice();return c.__wbindgen_free(r[0],r[1]*1,1),l}function Ve(e,t,n){const s=+t,i=+n,o=x(e,c.__wbindgen_malloc),r=h,l=c.classic_nes_unlock(o,r,s,i);if(l[2])throw w(l[1]);return w(l[0])}function Qe(e,t,n){let s,i,o,r,l,u;try{s=x(e,c.__wbindgen_malloc),i=h,o=x(t,c.__wbindgen_malloc),r=h,l=$(n,c.__wbindgen_malloc,c.__wbindgen_realloc),u=h}catch(v){throw l&&c.__wbindgen_free(l,u*1,1),o&&c.__wbindgen_free(o,r*1,1),s&&c.__wbindgen_free(s,i*1,1),v}const p=c.create_patch(s,i,o,r,l,u);if(p[3])throw w(p[2]);var b=I(p[0],p[1]).slice();return c.__wbindgen_free(p[0],p[1]*1,1),b}function Ke(e){let t,n;try{const o=x(e,c.__wbindgen_malloc),r=h,l=c.discover_sound_tracks(o,r);var s=l[0],i=l[1];if(l[3])throw s=0,i=0,w(l[2]);return t=s,n=i,C(s,i)}finally{c.__wbindgen_free(t,n,1)}}function Ze(e,t,n,s){const i=+t,o=+n,r=0,l=x(e,c.__wbindgen_malloc),u=h,p=c.expand_rom_bytes(l,u,i,o,r);if(p[2])throw w(p[1]);return w(p[0])}function Ye(e){let t,n;try{const o=$(e,c.__wbindgen_malloc,c.__wbindgen_realloc),r=h,l=c.export_save_schema(o,r);var s=l[0],i=l[1];if(l[3])throw s=0,i=0,w(l[2]);return t=s,n=i,C(s,i)}finally{c.__wbindgen_free(t,n,1)}}function Xe(e,t,n,s,i){let o,r;try{const p=+t,b=+n,v=+s;let g,f,y,S;try{g=x(e,c.__wbindgen_malloc),f=h,y=$(i,c.__wbindgen_malloc,c.__wbindgen_realloc),S=h}catch(E){throw y&&c.__wbindgen_free(y,S*1,1),g&&c.__wbindgen_free(g,f*1,1),E}const A=c.export_table_schema(g,f,p,b,v,y,S);var l=A[0],u=A[1];if(A[3])throw l=0,u=0,w(A[2]);return o=l,r=u,C(l,u)}finally{c.__wbindgen_free(o,r,1)}}function et(e,t,n,s){const i=+t,o=+n;let r,l,u,p;try{r=x(e,c.__wbindgen_malloc),l=h,u=$(s,c.__wbindgen_malloc,c.__wbindgen_realloc),p=h}catch(g){throw u&&c.__wbindgen_free(u,p*1,1),r&&c.__wbindgen_free(r,l*1,1),g}const b=c.extract_asset_bytes(r,l,i,o,u,p);if(b[3])throw w(b[2]);var v=I(b[0],b[1]).slice();return c.__wbindgen_free(b[0],b[1]*1,1),v}function tt(e,t){let n,s,i,o;try{n=x(e,c.__wbindgen_malloc),s=h,i=$(t,c.__wbindgen_malloc,c.__wbindgen_realloc),o=h}catch(u){throw i&&c.__wbindgen_free(i,o*1,1),n&&c.__wbindgen_free(n,s*1,1),u}const r=c.fix_save_checksums(n,s,i,o);if(r[3])throw w(r[2]);var l=I(r[0],r[1]).slice();return c.__wbindgen_free(r[0],r[1]*1,1),l}function at(){let e,t;try{const n=c.gbakit_version();return e=n[0],t=n[1],C(n[0],n[1])}finally{c.__wbindgen_free(e,t,1)}}function st(e){let t,n;try{const o=x(e,c.__wbindgen_malloc),r=h,l=c.generate_asset_map(o,r);var s=l[0],i=l[1];if(l[3])throw s=0,i=0,w(l[2]);return t=s,n=i,C(s,i)}finally{c.__wbindgen_free(t,n,1)}}function nt(e){let t,n;try{const o=x(e,c.__wbindgen_malloc),r=h,l=c.inspect_rom(o,r);var s=l[0],i=l[1];if(l[3])throw s=0,i=0,w(l[2]);return t=s,n=i,C(s,i)}finally{c.__wbindgen_free(t,n,1)}}function it(e,t){let n,s;try{let r,l,u,p;try{r=x(e,c.__wbindgen_malloc),l=h,u=$(t,c.__wbindgen_malloc,c.__wbindgen_realloc),p=h}catch(v){throw u&&c.__wbindgen_free(u,p*1,1),r&&c.__wbindgen_free(r,l*1,1),v}const b=c.inspect_save(r,l,u,p);var i=b[0],o=b[1];if(b[3])throw i=0,o=0,w(b[2]);return n=i,s=o,C(i,o)}finally{c.__wbindgen_free(n,s,1)}}function ot(){let e,t;try{const n=c.list_save_definitions();return e=n[0],t=n[1],C(n[0],n[1])}finally{c.__wbindgen_free(e,t,1)}}function rt(e,t,n){let s,i,o,r,l,u;try{s=x(e,c.__wbindgen_malloc),i=h,o=$(t,c.__wbindgen_malloc,c.__wbindgen_realloc),r=h,l=$(n,c.__wbindgen_malloc,c.__wbindgen_realloc),u=h}catch(v){throw l&&c.__wbindgen_free(l,u*1,1),o&&c.__wbindgen_free(o,r*1,1),s&&c.__wbindgen_free(s,i*1,1),v}const p=c.patch_save(s,i,o,r,l,u);if(p[3])throw w(p[2]);var b=I(p[0],p[1]).slice();return c.__wbindgen_free(p[0],p[1]*1,1),b}function dt(e,t,n,s,i,o,r){const l=+t,u=+n,p=+o,b=+r;let v,g,f,y,S,A;try{v=x(e,c.__wbindgen_malloc),g=h,f=$(s,c.__wbindgen_malloc,c.__wbindgen_realloc),y=h,S=x(i,c.__wbindgen_malloc),A=h}catch(O){throw S&&c.__wbindgen_free(S,A*1,1),f&&c.__wbindgen_free(f,y*1,1),v&&c.__wbindgen_free(v,g*1,1),O}const E=c.preview_asset_rgba(v,g,l,u,f,y,S,A,p,b);if(E[2])throw w(E[1]);return w(E[0])}function ct(e,t,n,s){const i=+t,o=+n;let r,l,u,p;try{r=x(e,c.__wbindgen_malloc),l=h,u=$(s,c.__wbindgen_malloc,c.__wbindgen_realloc),p=h}catch(v){throw u&&c.__wbindgen_free(u,p*1,1),r&&c.__wbindgen_free(r,l*1,1),v}const b=c.preview_palette_rgba(r,l,i,o,u,p);if(b[2])throw w(b[1]);return w(b[0])}function lt(e,t,n,s){let i,o;try{const u=+t,p=+n;let b,v,g,f;try{b=x(e,c.__wbindgen_malloc),v=h,g=$(s,c.__wbindgen_malloc,c.__wbindgen_realloc),f=h}catch(S){throw g&&c.__wbindgen_free(g,f*1,1),b&&c.__wbindgen_free(b,v*1,1),S}const y=c.preview_schema_asset(b,v,u,p,g,f);var r=y[0],l=y[1];if(y[3])throw r=0,l=0,w(y[2]);return i=r,o=l,C(r,l)}finally{c.__wbindgen_free(i,o,1)}}function pt(e,t,n,s){const i=+t,o=+n,r=+s,l=x(e,c.__wbindgen_malloc),u=h,p=c.render_sound_track_wav(l,u,i,o,r);if(p[3])throw w(p[2]);var b=I(p[0],p[1]).slice();return c.__wbindgen_free(p[0],p[1]*1,1),b}function ut(e,t,n,s,i,o,r,l,u,p,b){const v=+t,g=+n,f=+i,y=+o,S=+u,A=+p,E=+b;let O,re,Q,de,K,ce,Z,le;try{O=x(e,c.__wbindgen_malloc),re=h,Q=$(s,c.__wbindgen_malloc,c.__wbindgen_realloc),de=h,K=$(r,c.__wbindgen_malloc,c.__wbindgen_realloc),ce=h,Z=x(l,c.__wbindgen_malloc),le=h}catch(qe){throw Z&&c.__wbindgen_free(Z,le*1,1),K&&c.__wbindgen_free(K,ce*1,1),Q&&c.__wbindgen_free(Q,de*1,1),O&&c.__wbindgen_free(O,re*1,1),qe}const pe=c.render_tilemap_composite(O,re,v,g,Q,de,f,y,K,ce,Z,le,S,A,E);if(pe[2])throw w(pe[1]);return w(pe[0])}function mt(e,t,n,s,i,o){const r=+t,l=+n,u=+i;let p,b,v,g,f,y;try{p=x(e,c.__wbindgen_malloc),b=h,v=x(s,c.__wbindgen_malloc),g=h,f=$(o,c.__wbindgen_malloc,c.__wbindgen_realloc),y=h}catch(A){throw f&&c.__wbindgen_free(f,y*1,1),v&&c.__wbindgen_free(v,g*1,1),p&&c.__wbindgen_free(p,b*1,1),A}const S=c.replace_asset_and_diff(p,b,r,l,v,g,u,f,y);if(S[2])throw w(S[1]);return w(S[0])}function bt(e,t,n,s,i){const o=+t,r=+n,l=+i;let u,p,b,v;try{u=x(e,c.__wbindgen_malloc),p=h,b=x(s,c.__wbindgen_malloc),v=h}catch(f){throw b&&c.__wbindgen_free(b,v*1,1),u&&c.__wbindgen_free(u,p*1,1),f}const g=c.replace_asset_bytes(u,p,o,r,b,v,l);if(g[2])throw w(g[1]);return w(g[0])}function ft(e,t,n,s,i){const o=+t,r=+n;let l,u,p,b,v,g;try{l=x(e,c.__wbindgen_malloc),u=h,p=$(s,c.__wbindgen_malloc,c.__wbindgen_realloc),b=h,v=$(i,c.__wbindgen_malloc,c.__wbindgen_realloc),g=h}catch(S){throw v&&c.__wbindgen_free(v,g*1,1),p&&c.__wbindgen_free(p,b*1,1),l&&c.__wbindgen_free(l,u*1,1),S}const f=c.replace_schema_asset(l,u,o,r,p,b,v,g);if(f[3])throw w(f[2]);var y=I(f[0],f[1]).slice();return c.__wbindgen_free(f[0],f[1]*1,1),y}function vt(e,t,n,s){let i,o;try{const u=+n,p=+s;let b,v,g,f;try{b=x(e,c.__wbindgen_malloc),v=h,g=$(t,c.__wbindgen_malloc,c.__wbindgen_realloc),f=h}catch(S){throw g&&c.__wbindgen_free(g,f*1,1),b&&c.__wbindgen_free(b,v*1,1),S}const y=c.scan_tables(b,v,g,f,u,p);var r=y[0],l=y[1];if(y[3])throw r=0,l=0,w(y[2]);return i=r,o=l,C(r,l)}finally{c.__wbindgen_free(i,o,1)}}function ht(e,t){let n,s;try{let r,l,u,p;try{r=x(e,c.__wbindgen_malloc),l=h,u=$(t,c.__wbindgen_malloc,c.__wbindgen_realloc),p=h}catch(v){throw u&&c.__wbindgen_free(u,p*1,1),r&&c.__wbindgen_free(r,l*1,1),v}const b=c.schema_decode_csv(r,l,u,p);var i=b[0],o=b[1];if(b[3])throw i=0,o=0,w(b[2]);return n=i,s=o,C(i,o)}finally{c.__wbindgen_free(n,s,1)}}function gt(e,t,n){let s,i,o,r,l,u;try{s=x(e,c.__wbindgen_malloc),i=h,o=$(t,c.__wbindgen_malloc,c.__wbindgen_realloc),r=h,l=$(n,c.__wbindgen_malloc,c.__wbindgen_realloc),u=h}catch(v){throw l&&c.__wbindgen_free(l,u*1,1),o&&c.__wbindgen_free(o,r*1,1),s&&c.__wbindgen_free(s,i*1,1),v}const p=c.schema_patch_csv(s,i,o,r,l,u);if(p[3])throw w(p[2]);var b=I(p[0],p[1]).slice();return c.__wbindgen_free(p[0],p[1]*1,1),b}function yt(){return{__proto__:null,"./gbakit_wasm_bg.js":{__proto__:null,__wbg___wbindgen_throw_4c88d8bf264fd984:function(t,n){throw new Error(C(t,n))},__wbg_new_cd4348290afae586:function(){return new Object},__wbg_new_from_slice_b8daf545a41c6aa0:function(t,n){return new Uint8Array(I(t,n))},__wbg_set_2793479888329cb6:function(){return wt(function(t,n,s){return Reflect.set(t,n,s)},arguments)},__wbindgen_generic_0000000000000001:function(t){return t},__wbindgen_generic_0000000000000002:function(t,n){return C(t,n)},__wbindgen_init_externref_table:function(){const t=c.__wbindgen_externrefs;t.set(0,void 0),t.set(1024,void 0),t.set(1025,null),t.set(1026,!0),t.set(1027,!1)}}}}function _t(e){const t=c.__externref_table_alloc();return c.__wbindgen_externrefs.set(t,e),t}function I(e,t){return e=e>>>0,F().subarray(e/1,e/1+t)}function C(e,t){return e=e>>>0,St(F().subarray(e,e+t))}let J=null;function F(){return(J===null||J.byteLength===0)&&(J=new Uint8Array(c.memory.buffer)),J}function wt(e,t){try{return e.apply(this,t)}catch(n){const s=_t(n);c.__wbindgen_exn_store(s)}}function x(e,t){const n=t(e.length*1,1)>>>0;return F().set(e,n/1),h=e.length,n}function $(e,t,n){if(n===void 0){const l=G.encode(e),u=t(l.length,1)>>>0;return F().subarray(u,u+l.length).set(l),h=l.length,u}let s=e.length,i=t(s,1)>>>0;const o=F();let r=0;for(;r<s;r++){const l=e.charCodeAt(r);if(l>127)break;o[i+r]=l}if(r!==s){r!==0&&(e=e.slice(r)),i=n(i,s,s=r+e.length*3,1)>>>0;const l=F().subarray(i+r,i+s),u=G.encodeInto(e,l);r+=u.written,i=n(i,s,r,1)>>>0}return h=r,i}function w(e){const t=c.__wbindgen_externrefs.get(e);return c.__externref_table_dealloc(e),t}let Y=new TextDecoder("utf-8",{ignoreBOM:!0});Y.decode();const xt=2146435072;let ue=0;function St(e){return ue+=e.length,ue>=xt&&(Y=new TextDecoder("utf-8",{ignoreBOM:!0}),Y.decode(),ue=e.length),Y.decode(e)}const G=new TextEncoder;"encodeInto"in G||(G.encodeInto=function(e,t){const n=G.encode(e);return t.set(n),{read:e.length,written:n.length}});let h=0,c;function $t(e,t){return c=e.exports,J=null,c.__wbindgen_start(),c}async function kt(e,t){if(typeof Response=="function"&&e instanceof Response){if(!e.ok)throw new Error(`failed to fetch Wasm: ${e.status} ${e.statusText} fetching '${e.url}'`);if(typeof WebAssembly.instantiateStreaming=="function")try{return await WebAssembly.instantiateStreaming(e,t)}catch(i){if(n(e.type)&&e.headers.get("Content-Type")!=="application/wasm")console.warn("`WebAssembly.instantiateStreaming` failed because your server does not serve Wasm with `application/wasm` MIME type. Falling back to `WebAssembly.instantiate` which is slower. Original error:\n",i);else throw i}const s=await e.arrayBuffer();return await WebAssembly.instantiate(s,t)}else{const s=await WebAssembly.instantiate(e,t);return s instanceof WebAssembly.Instance?{instance:s,module:e}:s}function n(s){switch(s){case"basic":case"cors":case"default":return!0}return!1}}let z;async function Bt(e){return c!==void 0?c:(z===void 0&&(z=At(e),z.catch(()=>{z=void 0})),z)}async function At(e){e!==void 0&&(Object.getPrototypeOf(e)===Object.prototype?{module_or_path:e}=e:console.warn("using deprecated parameters for the initialization function; pass a single object instead")),e===void 0&&(e=new URL(""+new URL("gbakit_wasm_bg-CGE_rqOg.wasm",import.meta.url).href,import.meta.url));const t=yt();(typeof e=="string"||typeof Request=="function"&&e instanceof Request||typeof URL=="function"&&e instanceof URL)&&(e=fetch(e));const{instance:n,module:s}=await kt(await e,t);return $t(n)}const Mt=""+new URL("gbakit_wasm_bg-CGE_rqOg.wasm",import.meta.url).href;let me=null;function Ct(){return me||(me=Bt({module_or_path:Mt}).then(()=>{})),me}function Et(){return at()}function It(e){return JSON.parse(nt(e))}function Ot(e){return JSON.parse(st(e))}function ke(e,t,n,s,i,o,r){const l=dt(e,t,n,s,i,o,r);return{width:l.width,height:l.height,rgba:l.rgba instanceof Uint8Array?l.rgba:new Uint8Array(l.rgba)}}function Lt(e,t,n,s){const i=ct(e,t,n,s);return{count:i.count,sub_palettes:i.sub_palettes,width:i.width,height:i.height,rgba:i.rgba instanceof Uint8Array?i.rgba:new Uint8Array(i.rgba)}}function xe(e,t,n,s){return et(e,t,n,s)}function Oe(e,t,n,s,i){const o=bt(e,t,n,s,i);return{rom:o.rom instanceof Uint8Array?o.rom:new Uint8Array(o.rom),relocated:!!o.relocated,new_offset:o.new_offset,patched_pointers:o.patched_pointers}}function Nt(){return JSON.parse(ot())}function Le(e,t){return JSON.parse(it(e,t))}function Tt(e,t,n){return rt(e,t,JSON.stringify(n))}function Pt(e,t){return tt(e,t)}function Rt(e){return Ye(e)}function Dt(e,t,n,s){const i=Ze(e,t,n);return{rom:i.rom instanceof Uint8Array?i.rom:new Uint8Array(i.rom),report:JSON.parse(i.report_json)}}function jt(e,t,n){const s=Ve(e,t,n);return{bytes:s.bytes instanceof Uint8Array?s.bytes:new Uint8Array(s.bytes),report:JSON.parse(s.report_json)}}function Be(e,t,n){return Qe(e,t,n)}function Ft(e,t){return We(e,t)}function Ut(e,t,n,s){return JSON.parse(vt(e,t,n,s))}function zt(e,t,n,s,i){return Xe(e,t,n,s,i)}function Jt(e,t){return ht(e,t)}function Gt(e,t,n){return gt(e,t,n)}function Ht(e,t,n,s){return JSON.parse(lt(e,t,n,s))}function ve(e,t,n,s,i){return ft(e,t,n,s,i)}function qt(e,t,n,s,i,o,r,l,u,p,b){const v=ut(e,t,n,s,i,o,r,l,u,p,b);return{width:v.width,height:v.height,rgba:v.rgba instanceof Uint8Array?v.rgba:new Uint8Array(v.rgba)}}function Wt(e){return JSON.parse(Ke(e))}function Vt(e,t,n,s){return pt(e,t,n,s)}function Qt(e,t,n,s,i,o){const r=mt(e,t,n,s,i,o);return{rom:r.rom instanceof Uint8Array?r.rom:new Uint8Array(r.rom),patch:r.patch instanceof Uint8Array?r.patch:new Uint8Array(r.patch),relocated:!!r.relocated,new_offset:r.new_offset,patched_pointers:r.patched_pointers}}const Ae=[{id:"all",label:"All"},{id:"images",label:"Images / Tiles"},{id:"tilemaps",label:"Tilemaps"},{id:"palettes",label:"Palettes"},{id:"audio",label:"Audio"},{id:"text",label:"Text"},{id:"tables",label:"Tables"},{id:"other",label:"Other"}];function Ne(e){const t=(e.format_id??"").trim();return t.startsWith("compress.")?t:e.mapping?.kind==="compressed"?t||"compress.unknown":null}function V(e){const t=(e.mapping?.inner_format??"").trim();if(t)return t;const n=(e.format_id??"").trim();return n&&!n.startsWith("compress.")?n:""}function U(e){const t=V(e).toLowerCase(),n=(e.format_id??"").toLowerCase(),s=`${t} ${n}`,i=e.mapping?.kind,o=e.mapping?.opaque_class;return t.includes("palette")||t.includes("bgr555")||n.includes("palette")||n.includes("bgr555")||e.id.startsWith("pal")?"palettes":t.includes("tilemap")||t.includes("screenblock")||n.includes("tilemap")||n.includes("screenblock")?"tilemaps":i==="raw-image"||t.startsWith("gfx.")||t.includes("4bpp")||t.includes("8bpp")||t.includes("tile")||t.includes("bitmap")||t.includes("sprite")||n.startsWith("gfx.")||n.includes("4bpp")||n.includes("8bpp")?"images":i==="raw-audio"||s.includes("audio.")||s.includes("m4a")||s.includes("sound")||s.includes("song")||s.includes("pcm")||s.includes("gax")||s.includes("musyx")?"audio":s.includes("text.")||s.includes("string")||s.includes("font")||o==="script"?"text":s.includes("table.")||s.includes("gba.data.schema")||s.includes("pointer")||s.includes("record")||o==="table"?"tables":"other"}function Te(e){return U(e)==="palettes"}function H(e){const t=Ne(e),n=V(e).toLowerCase(),i=(typeof e.mapping?.params?.bpp=="number"?e.mapping.params.bpp:null)===8||n.includes("8bpp")||(e.format_id??"").includes("8bpp");return t?i?`${t}-8bpp`:`${t}-4bpp`:n||(e.format_id??(i?"8bpp":"4bpp"))}function Kt(e){const t=e.mapping?.relations?.palette;if(typeof t=="string"&&t.length>0)return t;if(Array.isArray(t)&&t.length>0)return t[0];const n=e.mapping?.paired_with;return typeof n=="string"&&n.length>0?n:Array.isArray(n)&&n.length>0?n[0]:null}function Zt(e){const t=e.mapping?.params?.width;return typeof t=="number"&&Number.isFinite(t)&&t>0?Math.round(t):null}function Yt(e){const t=e.mapping?.params?.palette_index;return typeof t=="number"&&Number.isFinite(t)&&t>=0?Math.floor(t):0}function M(e,t,n="application/octet-stream"){const s=new Uint8Array(e.byteLength);s.set(e);const i=new Blob([s],{type:n}),o=URL.createObjectURL(i),r=document.createElement("a");r.href=o,r.download=t,document.body.appendChild(r),r.click(),r.remove(),setTimeout(()=>URL.revokeObjectURL(o),1e3)}function be(e,t,n="text/plain;charset=utf-8"){const s=new Blob([e],{type:n}),i=URL.createObjectURL(s),o=document.createElement("a");o.href=i,o.download=t,document.body.appendChild(o),o.click(),o.remove(),setTimeout(()=>URL.revokeObjectURL(i),1e3)}function B(e,t=8){return`0x${(e>>>0).toString(16).toUpperCase().padStart(t,"0")}`}function k(e){return e<1024?`${e} B`:e<1024*1024?`${(e/1024).toFixed(1)} KiB`:`${(e/(1024*1024)).toFixed(2)} MiB`}function _(e){return e.replace(/&/g,"&amp;").replace(/</g,"&lt;").replace(/>/g,"&gt;").replace(/"/g,"&quot;").replace(/'/g,"&#39;")}function P(e){return e.arrayBuffer().then(t=>new Uint8Array(t))}const Xt="gbakit-workbench-mods",ea=1,N="projects";function Se(){return new Promise((e,t)=>{if(typeof indexedDB>"u"){t(new Error("IndexedDB is unavailable in this browser context"));return}const n=indexedDB.open(Xt,ea);n.onupgradeneeded=()=>{const s=n.result;s.objectStoreNames.contains(N)||s.createObjectStore(N,{keyPath:"romSha256"})},n.onsuccess=()=>e(n.result),n.onerror=()=>t(n.error??new Error("Failed to open IndexedDB"))})}async function ta(e){if(!e.romSha256)return;const t=await Se();try{await new Promise((n,s)=>{const i=t.transaction(N,"readwrite");i.objectStore(N).put(e),i.oncomplete=()=>n(),i.onerror=()=>s(i.error??new Error("IndexedDB transaction failed")),i.onabort=()=>s(i.error??new Error("IndexedDB transaction aborted"))})}finally{t.close()}}async function aa(e){if(!e)return null;const t=await Se();try{return await new Promise((n,s)=>{const r=t.transaction(N,"readonly").objectStore(N).get(e);r.onsuccess=()=>n(r.result??null),r.onerror=()=>s(r.error??new Error("Failed to read mod project"))})}finally{t.close()}}async function sa(e){if(!e)return;const t=await Se();try{await new Promise((n,s)=>{const i=t.transaction(N,"readwrite");i.objectStore(N).delete(e),i.oncomplete=()=>n(),i.onerror=()=>s(i.error??new Error("Failed to delete mod project"))})}finally{t.close()}}function na(e){let n="";for(let s=0;s<e.length;s+=32768){const i=e.subarray(s,Math.min(s+32768,e.length));n+=String.fromCharCode(...i)}return btoa(n)}function ia(e){const t=atob(e),n=new Uint8Array(t.length);for(let s=0;s<t.length;s++)n[s]=t.charCodeAt(s);return n}function oa(e){return JSON.stringify(e,null,2)}function ra(e,t){let n;try{n=JSON.parse(e)}catch(l){throw new Error(`Invalid .gbakit-mod.json syntax: ${String(l)}`)}if(!n||typeof n!="object"||Array.isArray(n))throw new Error("Invalid .gbakit-mod.json: root must be a JSON object");const s=n;if(s.schema!=="gbakit.mod-project/1")throw new Error(`Unsupported mod project schema ${JSON.stringify(s.schema)}; expected "gbakit.mod-project/1"`);const i=typeof s.romSha256=="string"?s.romSha256.trim().toLowerCase():"";if(!i)throw new Error("Invalid .gbakit-mod.json: missing romSha256");if(t&&t.trim().toLowerCase()!==i)throw new Error(`ROM SHA-256 mismatch: mod project targets ${i.slice(0,16)}... but loaded ROM is ${t.slice(0,16)}...`);if(!Array.isArray(s.entries))throw new Error("Invalid .gbakit-mod.json: entries must be an array");const o=new Set,r=[];for(let l=0;l<s.entries.length;l++){const u=s.entries[l];if(!u||typeof u!="object")throw new Error(`Invalid .gbakit-mod.json: entry #${l} must be an object`);const p=typeof u.id=="string"?u.id.trim():"";if(!p)throw new Error(`Invalid .gbakit-mod.json: entry #${l} missing non-empty id`);if(o.has(p))throw new Error(`Duplicate entry ID "${p}" in .gbakit-mod.json`);o.add(p);const b=u.kind;if(b!=="asset-bytes"&&b!=="schema-json")throw new Error(`Invalid mod entry "${p}": unsupported kind ${JSON.stringify(b)}`);const v=Number(u.offset),g=Number(u.capacity);if(!Number.isInteger(v)||v<0)throw new Error(`Invalid mod entry "${p}": offset must be a non-negative integer`);if(!Number.isInteger(g)||g<=0)throw new Error(`Invalid mod entry "${p}": capacity must be a positive integer`);if(b==="asset-bytes"&&typeof u.bytesBase64!="string")throw new Error(`Invalid mod entry "${p}": asset-bytes requires bytesBase64`);if(b==="schema-json"&&(typeof u.schemaJson!="string"||typeof u.editsJson!="string"))throw new Error(`Invalid mod entry "${p}": schema-json requires schemaJson and editsJson`);r.push({id:p,kind:b,label:typeof u.label=="string"&&u.label?u.label:p,offset:v,capacity:g,allowRelocate:!!u.allowRelocate,bytesBase64:typeof u.bytesBase64=="string"?u.bytesBase64:void 0,schemaJson:typeof u.schemaJson=="string"?u.schemaJson:void 0,editsJson:typeof u.editsJson=="string"?u.editsJson:void 0,createdAt:typeof u.createdAt=="string"?u.createdAt:new Date().toISOString()})}return{schema:"gbakit.mod-project/1",romSha256:i,romTitle:typeof s.romTitle=="string"?s.romTitle:"",romGameCode:typeof s.romGameCode=="string"?s.romGameCode:"",entries:r,updatedAt:typeof s.updatedAt=="string"?s.updatedAt:new Date().toISOString()}}const a={version:"loading...",activeTab:"inspector",romBytes:null,romName:"",romInspection:null,assetMap:null,assetDomain:"all",assetSearch:"",selectedAssetId:null,selectedPaletteId:"",subPaletteIndex:0,subPaletteCount:1,tilesPerRow:0,zoom:2,replaceFileBytes:null,replaceFileName:"",selectedTilesetId:"",tilemapWidthTiles:32,tilemapIs8bpp:!1,hexOffset:0,saveDefs:[],selectedSaveGameCode:"",saveSearch:"",savBytes:null,savName:"",savInspection:null,savPendingEdits:new Map,tableScan:null,selectedTable:null,activeSchemaJson:"",activeCsvText:"",patchApplyOrigBytes:null,patchApplyOrigName:"",patchApplyPatchBytes:null,patchApplyPatchName:"",patchCreateOrigBytes:null,patchCreateOrigName:"",patchCreateModBytes:null,patchCreateModName:"",modQueue:[],audioDiscoveredForSha256:null,audioDiscovery:null,selectedAudioTrackIndex:null,audioMuteBits:0,audioSoloChannel:null,audioDurationSec:5,audioWavBytes:null,audioBlobUrl:null},Me=400,he=256;function d(e){const t=document.getElementById(e);if(!t)throw new Error(`Missing element #${e}`);return t}function m(e,t,n=""){const s=d(e);if(t==="clear"||!n){s.innerHTML="";return}const i=t==="err"?' role="alert"':' role="status"';s.innerHTML=`<div class="notice notice-${t}"${i}>${_(n)}</div>`}function j(e,t,n){e.addEventListener("click",()=>t.click()),e.addEventListener("dragover",s=>{s.preventDefault(),e.classList.add("dragover")}),e.addEventListener("dragleave",()=>e.classList.remove("dragover")),e.addEventListener("drop",s=>{s.preventDefault(),e.classList.remove("dragover");const i=s.dataTransfer?.files?.[0];i&&n(i)}),t.addEventListener("change",()=>{const s=t.files?.[0];s&&(n(s),t.value="")})}function ge(e){if(!e)return!1;const t=(e.format_id??"").toLowerCase(),n=V(e).toLowerCase();return(t==="gba.data.schema"||n==="gba.data.schema")&&e.mapping?.params?.schema!==void 0}function da(){const e=d("app");e.innerHTML=`
    <header class="topbar">
      <div class="brand">
        <span class="brand-logo">GBAKIT</span>
        <div>
          <h1>GBA Browser Workbench</h1>
          <div class="brand-sub">100% Local WebAssembly ROM, Asset, Save, Table, Audio &amp; Mod Studio</div>
        </div>
      </div>
      <div class="rom-loader-bar">
        <div id="rom-dropzone" class="dropzone-inline" data-testid="rom-dropzone">
          <span>Load GBA ROM (.gba)</span>
          <span class="badge badge-info">Drop or Click</span>
        </div>
        <button id="clear-rom-btn" class="btn btn-sm btn-danger" disabled data-testid="clear-rom-btn">Clear ROM</button>
        <input id="rom-file-input" class="visually-hidden" type="file" accept=".gba,.bin,.rom" data-testid="rom-file-input" />
      </div>
    </header>

    <nav class="nav-tabs" role="tablist">
      <button class="nav-tab active" data-tab="inspector" data-testid="tab-inspector" role="tab">1. ROM Inspector &amp; Tools</button>
      <button class="nav-tab" data-tab="assets" data-testid="tab-assets" role="tab">2. Asset Browser &amp; Previewer</button>
      <button class="nav-tab" data-tab="saves" data-testid="tab-saves" role="tab">3. Save Editor</button>
      <button class="nav-tab" data-tab="tables" data-testid="tab-tables" role="tab">4. Data Tables &amp; Schema CSV</button>
      <button class="nav-tab" data-tab="patcher" data-testid="tab-patcher" role="tab">5. Patcher &amp; Mod Studio</button>
      <button class="nav-tab" data-tab="audio" data-testid="tab-audio" role="tab">6. Audio / BGM Player</button>
    </nav>

    <main class="main-content">
      <!-- TAB 1: ROM INSPECTOR & TOOLS -->
      <section id="panel-inspector" class="tab-panel active" data-testid="panel-inspector">
        <div id="inspector-notice" data-testid="inspector-notice"></div>
        <div id="inspector-empty" class="card">
          <p class="muted" style="margin:0;">Load a <code>.gba</code> ROM above to inspect its header, audio engines, peripherals, Classic NES protection, free space, and ROM tools.</p>
        </div>
        <div id="inspector-body" style="display:none;">
          <div class="card">
            <div class="card-header">
              <h2 class="card-title">ROM Header &amp; Metadata</h2>
              <div id="inspector-badges"></div>
            </div>
            <div id="inspector-header-grid" class="kv-grid"></div>
          </div>

          <div class="grid-2">
            <div class="card">
              <div class="card-header">
                <h2 class="card-title">Audio Engines, Peripherals &amp; SDK Save Tags</h2>
              </div>
              <div id="inspector-engines"></div>
            </div>
            <div class="card">
              <div class="card-header">
                <h2 class="card-title">Free Space &amp; Classic NES Protection</h2>
              </div>
              <div id="inspector-freespace"></div>
            </div>
          </div>

          <div class="grid-2">
            <div class="card">
              <div class="card-header">
                <h2 class="card-title">ROM Expander</h2>
              </div>
              <div class="form-row">
                <div class="form-field">
                  <label for="expand-size-select">Target Size</label>
                  <select id="expand-size-select" data-testid="expand-size-select">
                    <option value="0">Next Pow2</option>
                    <option value="4194304">4 MiB (4m)</option>
                    <option value="8388608">8 MiB (8m)</option>
                    <option value="16777216">16 MiB (16m)</option>
                    <option value="33554432">32 MiB (32m)</option>
                  </select>
                </div>
                <div class="form-field">
                  <label for="expand-fill-select">Fill Byte</label>
                  <select id="expand-fill-select" data-testid="expand-fill-select">
                    <option value="255">0xFF (Flash Erased)</option>
                    <option value="0">0x00 (Zeroes)</option>
                  </select>
                </div>
                <label class="checkbox-label" style="margin-top:16px;">
                  <input id="expand-load-checkbox" type="checkbox" checked data-testid="expand-load-checkbox" />
                  Load expanded ROM into workbench
                </label>
              </div>
              <div class="form-row">
                <button id="expand-rom-btn" class="btn btn-primary" data-testid="expand-rom-btn">Expand &amp; Download .gba</button>
              </div>
              <div id="expand-notice"></div>
            </div>

            <div class="card">
              <div class="card-header">
                <h2 class="card-title">Classic NES / Famicom Mini Unlock</h2>
              </div>
              <div class="form-row">
                <label class="checkbox-label">
                  <input id="cnes-mirror-only" type="checkbox" data-testid="cnes-mirror-only" />
                  <code>--mirror-only</code> (ROM mirror check only)
                </label>
                <div class="form-field">
                  <label for="cnes-output-mode">Output Mode</label>
                  <select id="cnes-output-mode" data-testid="cnes-output-mode">
                    <option value="ips">IPS Patch (.ips)</option>
                    <option value="gba">Unlocked ROM (.gba)</option>
                  </select>
                </div>
              </div>
              <div class="form-row">
                <button id="cnes-unlock-btn" class="btn btn-primary" data-testid="cnes-unlock-btn">Generate Classic NES Unlock</button>
              </div>
              <div id="cnes-notice"></div>
            </div>
          </div>
        </div>
      </section>

      <!-- TAB 2: ASSET BROWSER & PREVIEWER -->
      <section id="panel-assets" class="tab-panel" data-testid="panel-assets">
        <div class="card">
          <div class="card-header">
            <h2 class="card-title">Asset Map Browser</h2>
            <div class="form-row" style="margin:0;">
              <input id="asset-search-input" type="search" placeholder="Filter by ID, offset, format..." data-testid="asset-search-input" />
              <button id="scan-assets-btn" class="btn btn-primary" data-testid="scan-assets-btn">Generate Asset Map</button>
              <label class="btn" for="import-asset-map-input">Import Asset Map JSON</label>
              <input id="import-asset-map-input" class="visually-hidden" type="file" accept=".json" data-testid="import-asset-map-input" />
            </div>
          </div>
          <div id="asset-domain-tabs" class="pill-bar" data-testid="asset-domain-tabs"></div>
          <div id="asset-notice"></div>
        </div>

        <div class="split-pane">
          <div class="card">
            <div class="card-header">
              <h3 class="card-title">Discovered Assets</h3>
              <span id="asset-count-label" class="muted mono">0 entries</span>
            </div>
            <div class="table-wrap">
              <table data-testid="asset-table">
                <thead>
                  <tr>
                    <th>ID</th>
                    <th>Offset</th>
                    <th>Size</th>
                    <th>Format / Codec</th>
                  </tr>
                </thead>
                <tbody id="asset-table-body"></tbody>
              </table>
            </div>
          </div>

          <div class="card">
            <div class="card-header">
              <h3 class="card-title">Preview &amp; Surgical Replace</h3>
              <span id="asset-selected-meta" class="muted mono">No asset selected</span>
            </div>
            <div class="form-row">
              <div class="form-field">
                <label for="palette-select">Palette</label>
                <select id="palette-select" data-testid="palette-select">
                  <option value="">Grayscale (Default)</option>
                </select>
              </div>
              <div class="form-field">
                <label for="subpalette-select">Sub-Palette (16-color BGR555)</label>
                <select id="subpalette-select" data-testid="subpalette-select">
                  <option value="0">#0</option>
                </select>
              </div>
              <div class="form-field">
                <label for="tiles-per-row-select">Tiles / Row</label>
                <select id="tiles-per-row-select" data-testid="tiles-per-row-select">
                  <option value="0">Auto</option>
                  <option value="1">1</option>
                  <option value="2">2</option>
                  <option value="4">4</option>
                  <option value="8">8</option>
                  <option value="12">12</option>
                  <option value="16">16</option>
                  <option value="24">24</option>
                  <option value="32">32</option>
                </select>
              </div>
              <div class="form-field">
                <label for="zoom-select">Zoom</label>
                <select id="zoom-select" data-testid="zoom-select">
                  <option value="1">1x</option>
                  <option value="2" selected>2x</option>
                  <option value="4">4x</option>
                </select>
              </div>
            </div>

            <!-- Composite Tilemap Controls (visible when a tilemap entry is selected) -->
            <div id="tilemap-composite-controls" class="form-row" style="display:none;padding:8px;border:1px solid var(--border-subtle);border-radius:6px;background:var(--bg);" data-testid="tilemap-composite-controls">
              <div class="form-field">
                <label for="tilemap-tileset-select">Composite Tileset</label>
                <select id="tilemap-tileset-select" data-testid="tilemap-tileset-select">
                  <option value="">Select Tileset...</option>
                </select>
              </div>
              <div class="form-field">
                <label for="tilemap-width-select">Map Width (Tiles)</label>
                <select id="tilemap-width-select" data-testid="tilemap-width-select">
                  <option value="16">16</option>
                  <option value="32" selected>32</option>
                  <option value="64">64</option>
                </select>
              </div>
              <label class="checkbox-label" style="margin-top:14px;">
                <input id="tilemap-8bpp-checkbox" type="checkbox" data-testid="tilemap-8bpp-checkbox" />
                8bpp
              </label>
              <button id="tilemap-render-composite-btn" class="btn btn-primary" style="margin-top:14px;" data-testid="tilemap-render-composite-btn">Render Composite</button>
            </div>

            <div class="canvas-stage" data-testid="asset-canvas-stage">
              <canvas id="asset-preview-canvas" width="1" height="1" data-testid="asset-preview-canvas"></canvas>
            </div>
            <div id="asset-preview-info" class="muted mono" style="margin-top:6px;font-size:11px;"></div>

            <!-- Inline gba.data.schema JSON Editor (visible when a gba.data.schema entry is selected) -->
            <div id="schema-editor-panel" style="display:none;margin-top:12px;padding-top:10px;border-top:1px solid var(--border-subtle);" data-testid="schema-editor-panel">
              <div class="form-field" style="margin-bottom:8px;">
                <label for="schema-editor-textarea">gba.data.schema Inline JSON Editor</label>
                <textarea id="schema-editor-textarea" rows="10" data-testid="schema-editor-textarea"></textarea>
              </div>
              <div class="form-row">
                <button id="schema-patch-btn" class="btn btn-success" data-testid="schema-patch-btn">Patch Schema &amp; Download .gba</button>
                <button id="schema-queue-mod-btn" class="btn btn-primary" data-testid="schema-queue-mod-btn">Queue Schema Edit to Mod Studio</button>
              </div>
            </div>

            <div class="form-row" style="margin-top:12px;padding-top:10px;border-top:1px solid var(--border-subtle);">
              <button id="asset-extract-btn" class="btn" disabled data-testid="asset-extract-btn">Extract / Download Bytes</button>
              <label class="btn" for="asset-replace-input">Choose Replacement File</label>
              <input id="asset-replace-input" class="visually-hidden" type="file" data-testid="asset-replace-input" />
              <label class="checkbox-label">
                <input id="asset-allow-relocate" type="checkbox" checked data-testid="asset-allow-relocate" />
                Allow Relocate
              </label>
              <button id="asset-replace-btn" class="btn btn-success" disabled data-testid="asset-replace-btn">Repack &amp; Download .gba</button>
              <select id="asset-patch-format" data-testid="asset-patch-format" title="1-Click Patch Format">
                <option value="ips">IPS</option>
                <option value="bps">BPS</option>
                <option value="ups">UPS</option>
              </select>
              <button id="asset-replace-diff-btn" class="btn btn-primary" disabled data-testid="asset-replace-diff-btn">Download IPS/BPS Patch</button>
              <button id="asset-queue-mod-btn" class="btn" disabled data-testid="asset-queue-mod-btn">Queue to Mod Studio</button>
            </div>
            <div id="asset-action-notice"></div>
          </div>
        </div>

        <!-- Hex + ASCII Inspector -->
        <div id="hex-inspector-card" class="card" data-testid="hex-inspector-card">
          <div class="card-header">
            <h3 class="card-title">Hex + ASCII Inspector</h3>
            <div class="form-row" style="margin:0;">
              <input id="hex-jump-input" type="text" class="mono" placeholder="0x000000" style="width:120px;" data-testid="hex-jump-input" />
              <button id="hex-jump-btn" class="btn btn-sm btn-primary" data-testid="hex-jump-btn">Go</button>
              <button id="hex-prev-btn" class="btn btn-sm" data-testid="hex-prev-btn">Prev 256B</button>
              <button id="hex-next-btn" class="btn btn-sm" data-testid="hex-next-btn">Next 256B</button>
            </div>
          </div>
          <pre id="hex-inspector-view" class="hex-inspector-pre" data-testid="hex-inspector-view">Load a ROM to inspect bytes at any offset.</pre>
        </div>
      </section>

      <!-- TAB 3: SAVE EDITOR -->
      <section id="panel-saves" class="tab-panel" data-testid="panel-saves">
        <div class="card">
          <div class="card-header">
            <h2 class="card-title">GBA Save Editor (<span id="save-def-count" data-testid="save-def-count">0</span> Built-In Definitions)</h2>
            <div id="save-status-badges"></div>
          </div>
          <div class="form-row">
            <div class="form-field" style="flex:1;min-width:220px;">
              <label for="save-search-input">Search Save Definitions (Game Code or Title)</label>
              <input id="save-search-input" type="search" placeholder="Search e.g. BPEE, Emerald, AGSE, Mario..." data-testid="save-search-input" />
            </div>
            <div class="form-field" style="flex:1.4;min-width:260px;">
              <label for="save-def-select">Save Definition</label>
              <select id="save-def-select" data-testid="save-def-select"></select>
            </div>
            <div class="form-field">
              <label>Upload .sav</label>
              <div id="sav-dropzone" class="dropzone-inline" data-testid="sav-dropzone">
                <span>Load .sav File</span>
                <span class="badge badge-info">Drop or Click</span>
              </div>
              <input id="sav-file-input" class="visually-hidden" type="file" accept=".sav,.srm,.bin,.eep,.fla" data-testid="sav-file-input" />
            </div>
          </div>
          <div class="form-row">
            <button id="save-fix-checksums-btn" class="btn" disabled data-testid="save-fix-checksums-btn">Fix Checksums</button>
            <button id="save-apply-btn" class="btn btn-success" disabled data-testid="save-apply-btn">Apply Edits &amp; Download .sav</button>
            <button id="save-export-schema-btn" class="btn btn-primary" disabled data-testid="save-export-schema-btn">Export formatkit.schema/1 JSON</button>
            <button id="save-clear-btn" class="btn btn-danger" disabled data-testid="save-clear-btn">Clear Save</button>
          </div>
          <div id="save-notice"></div>
        </div>

        <div class="card">
          <div class="card-header">
            <h3 class="card-title">Decoded Save Fields</h3>
            <span id="save-field-count" class="muted mono">0 fields</span>
          </div>
          <div class="table-wrap">
            <table data-testid="save-fields-table">
              <thead>
                <tr>
                  <th>Field</th>
                  <th>Offset</th>
                  <th>Size</th>
                  <th>Type</th>
                  <th>Copy Group</th>
                  <th>Value (Editable)</th>
                </tr>
              </thead>
              <tbody id="save-fields-body"></tbody>
            </table>
          </div>
        </div>
      </section>

      <!-- TAB 4: DATA TABLES & SCHEMA CSV -->
      <section id="panel-tables" class="tab-panel" data-testid="panel-tables">
        <div class="card">
          <div class="card-header">
            <h2 class="card-title">Data Table Scanner &amp; Schema CSV Editor</h2>
            <div class="form-row" style="margin:0;">
              <select id="table-scan-kind" data-testid="table-scan-kind">
                <option value="all">All (Pointer + Record)</option>
                <option value="pointer">Pointer Tables Only</option>
                <option value="record">Record Tables Only</option>
              </select>
              <input id="table-min-entries" type="number" min="1" max="1000" value="4" style="width:90px;" title="Min entries/rows" data-testid="table-min-entries" />
              <button id="table-scan-btn" class="btn btn-primary" data-testid="table-scan-btn">Scan Loaded ROM</button>
            </div>
          </div>
          <div id="table-notice"></div>
        </div>

        <div class="split-pane">
          <div class="card">
            <div class="card-header">
              <h3 class="card-title">Discovered Tables</h3>
              <span id="table-count-label" class="muted mono">0 tables</span>
            </div>
            <div class="table-wrap">
              <table data-testid="tables-list-table">
                <thead>
                  <tr>
                    <th>Kind</th>
                    <th>Offset</th>
                    <th>Count</th>
                    <th>Stride</th>
                    <th>Metrics / Target</th>
                    <th>Actions</th>
                  </tr>
                </thead>
                <tbody id="tables-list-body"></tbody>
              </table>
            </div>
          </div>

          <div class="card">
            <div class="card-header">
              <h3 class="card-title">Schema JSON &amp; Editable CSV</h3>
              <div class="form-row" style="margin:0;">
                <button id="table-download-schema-btn" class="btn btn-sm" disabled data-testid="table-download-schema-btn">Download Schema JSON</button>
                <button id="table-decode-csv-btn" class="btn btn-sm btn-primary" disabled data-testid="table-decode-csv-btn">Decode to CSV</button>
                <button id="table-patch-csv-btn" class="btn btn-sm btn-success" disabled data-testid="table-patch-csv-btn">Patch CSV &amp; Download</button>
              </div>
            </div>
            <div class="form-field" style="margin-bottom:10px;">
              <label for="table-schema-textarea">formatkit.schema/1 JSON</label>
              <textarea id="table-schema-textarea" rows="7" placeholder="Select a discovered table and click Export Schema..." data-testid="table-schema-textarea"></textarea>
            </div>
            <div class="form-field">
              <label for="table-csv-textarea">Editable CSV</label>
              <textarea id="table-csv-textarea" rows="10" placeholder="Click Decode to CSV to edit rows..." data-testid="table-csv-textarea"></textarea>
            </div>
            <div id="table-csv-notice"></div>
          </div>
        </div>
      </section>

      <!-- TAB 5: PATCHER & MOD STUDIO -->
      <section id="panel-patcher" class="tab-panel" data-testid="panel-patcher">
        <div class="grid-2">
          <div class="card">
            <div class="card-header">
              <h2 class="card-title">Apply Patch (IPS / BPS / UPS)</h2>
            </div>
            <div class="form-row">
              <div id="patch-apply-orig-drop" class="dropzone-box" style="flex:1;" data-testid="patch-apply-orig-drop">
                <div class="mono" id="patch-apply-orig-label">Original ROM (.gba)</div>
                <div class="muted" style="font-size:11px;">Drop or click (or use loaded ROM)</div>
              </div>
              <input id="patch-apply-orig-input" class="visually-hidden" type="file" data-testid="patch-apply-orig-input" />
              <div id="patch-apply-patch-drop" class="dropzone-box" style="flex:1;" data-testid="patch-apply-patch-drop">
                <div class="mono" id="patch-apply-patch-label">Patch File (.ips / .bps / .ups)</div>
                <div class="muted" style="font-size:11px;">Auto-detects format</div>
              </div>
              <input id="patch-apply-patch-input" class="visually-hidden" type="file" accept=".ips,.bps,.ups" data-testid="patch-apply-patch-input" />
            </div>
            <div class="form-row">
              <button id="patch-apply-use-loaded-btn" class="btn btn-sm" data-testid="patch-apply-use-loaded-btn">Use Loaded ROM as Original</button>
              <button id="patch-apply-btn" class="btn btn-primary" data-testid="patch-apply-btn">Apply Patch &amp; Download ROM</button>
            </div>
            <div id="patch-apply-notice"></div>
          </div>

          <div class="card">
            <div class="card-header">
              <h2 class="card-title">Create Patch (IPS / BPS / UPS)</h2>
            </div>
            <div class="form-row">
              <div id="patch-create-orig-drop" class="dropzone-box" style="flex:1;" data-testid="patch-create-orig-drop">
                <div class="mono" id="patch-create-orig-label">Original ROM (.gba)</div>
                <div class="muted" style="font-size:11px;">Drop or click</div>
              </div>
              <input id="patch-create-orig-input" class="visually-hidden" type="file" data-testid="patch-create-orig-input" />
              <div id="patch-create-mod-drop" class="dropzone-box" style="flex:1;" data-testid="patch-create-mod-drop">
                <div class="mono" id="patch-create-mod-label">Modified ROM (.gba)</div>
                <div class="muted" style="font-size:11px;">Drop or click</div>
              </div>
              <input id="patch-create-mod-input" class="visually-hidden" type="file" data-testid="patch-create-mod-input" />
            </div>
            <div class="form-row">
              <div class="form-field">
                <label for="patch-create-format">Patch Format</label>
                <select id="patch-create-format" data-testid="patch-create-format">
                  <option value="ips">IPS (.ips)</option>
                  <option value="bps">BPS (.bps)</option>
                  <option value="ups">UPS (.ups)</option>
                </select>
              </div>
              <button id="patch-create-btn" class="btn btn-success" style="margin-top:14px;" data-testid="patch-create-btn">Create &amp; Download Patch</button>
            </div>
            <div id="patch-create-notice"></div>
          </div>
        </div>

        <!-- IndexedDB Multi-Asset Mod Studio -->
        <div class="card" data-testid="mod-studio-card">
          <div class="card-header">
            <h2 class="card-title">Multi-Asset Mod Studio (IndexedDB Persisted)</h2>
            <span id="mod-studio-count" class="badge badge-info" data-testid="mod-studio-count">0 queued</span>
          </div>
          <div class="form-row">
            <button id="mod-export-json-btn" class="btn btn-sm" disabled data-testid="mod-export-json-btn">Export .gbakit-mod.json</button>
            <label class="btn btn-sm" for="mod-import-json-input">Import .gbakit-mod.json</label>
            <input id="mod-import-json-input" class="visually-hidden" type="file" accept=".json,.gbakit-mod.json" data-testid="mod-import-json-input" />
            <button id="mod-clear-btn" class="btn btn-sm btn-danger" disabled data-testid="mod-clear-btn">Clear Queue</button>
            <select id="mod-build-format" data-testid="mod-build-format">
              <option value="ips">IPS (.ips)</option>
              <option value="bps">BPS (.bps)</option>
              <option value="ups">UPS (.ups)</option>
            </select>
            <button id="mod-build-patch-btn" class="btn btn-sm btn-primary" disabled data-testid="mod-build-patch-btn">Build Combined Patch</button>
            <button id="mod-build-rom-btn" class="btn btn-sm btn-success" disabled data-testid="mod-build-rom-btn">Build Patched .gba</button>
          </div>
          <div id="mod-studio-notice"></div>
          <div class="table-wrap" style="margin-top:8px;">
            <table data-testid="mod-studio-list">
              <thead>
                <tr>
                  <th>Entry ID</th>
                  <th>Kind</th>
                  <th>Offset</th>
                  <th>Capacity</th>
                  <th>Relocate</th>
                  <th>Actions</th>
                </tr>
              </thead>
              <tbody id="mod-studio-body"></tbody>
            </table>
          </div>
        </div>
      </section>

      <!-- TAB 6: AUDIO / BGM PLAYER (Lazy Discovery, Persistent <audio>) -->
      <section id="panel-audio" class="tab-panel" data-testid="panel-audio">
        <div class="card">
          <div class="card-header">
            <h2 class="card-title">GBA Audio / BGM Player (Lazy Discovery)</h2>
            <div class="form-row" style="margin:0;">
              <div class="form-field">
                <label for="audio-duration-select">Render Length</label>
                <select id="audio-duration-select" data-testid="audio-duration-select">
                  <option value="2">2s</option>
                  <option value="5" selected>5s</option>
                  <option value="10">10s</option>
                  <option value="15">15s</option>
                </select>
              </div>
              <button id="audio-rescan-btn" class="btn btn-sm" style="margin-top:14px;" data-testid="audio-rescan-btn">Rescan Audio</button>
            </div>
          </div>
          <div id="audio-engines-summary" class="form-row" data-testid="audio-engines-summary">
            <span class="muted">Visit this tab with a ROM loaded to lazily scan audio engines and tracks.</span>
          </div>
          <div class="audio-player-bar">
            <audio id="audio-bgm-player" controls data-testid="audio-bgm-player"></audio>
            <button id="audio-render-btn" class="btn btn-primary" disabled data-testid="audio-render-btn">Render Track WAV</button>
            <button id="audio-download-wav-btn" class="btn btn-success" disabled data-testid="audio-download-wav-btn">Download WAV</button>
          </div>
          <div id="audio-notice"></div>
        </div>

        <div class="split-pane">
          <div class="card">
            <div class="card-header">
              <h3 class="card-title">Discovered Tracks</h3>
              <span id="audio-track-count" class="muted mono" data-testid="audio-track-count">0 tracks</span>
            </div>
            <div class="table-wrap">
              <table data-testid="audio-tracks-table">
                <thead>
                  <tr>
                    <th>#</th>
                    <th>Track Name</th>
                    <th>Engine</th>
                    <th>Ch</th>
                    <th>Offset</th>
                  </tr>
                </thead>
                <tbody id="audio-tracks-body"></tbody>
              </table>
            </div>
          </div>

          <div class="card">
            <div class="card-header">
              <h3 class="card-title">Channel Mixer (Mute / Solo 0..7)</h3>
              <button id="audio-reset-mixer-btn" class="btn btn-sm" data-testid="audio-reset-mixer-btn">Reset Mixer</button>
            </div>
            <div id="audio-channel-mixer" class="channel-mixer-grid" data-testid="audio-channel-mixer"></div>
          </div>
        </div>
      </section>
    </main>

    <footer class="statusbar" data-testid="statusbar">
      <div class="statusbar-group">
        <span class="mono" id="status-version" data-testid="status-version">gbakit-wasm: initializing...</span>
        <span class="mono" id="status-rom" data-testid="status-rom">ROM: none</span>
        <span class="mono" id="status-sav" data-testid="status-sav">SAV: none</span>
      </div>
      <div class="statusbar-group">
        <span>Offline WebAssembly Mode • Zero Network Requests</span>
      </div>
    </footer>
  `}function q(){if(d("status-version").textContent=`gbakit v${a.version}`,d("clear-rom-btn").disabled=!a.romBytes,a.romBytes&&a.romInspection){const e=a.romInspection.header;d("status-rom").textContent=`ROM: ${a.romName} [${e.game_code}] (${k(a.romBytes.length)})`}else d("status-rom").textContent="ROM: none";a.savBytes?d("status-sav").textContent=`SAV: ${a.savName} (${k(a.savBytes.length)})`:d("status-sav").textContent="SAV: none"}function Pe(e){a.activeTab=e,document.querySelectorAll(".nav-tab").forEach(t=>{t.classList.toggle("active",t.dataset.tab===e)}),document.querySelectorAll(".tab-panel").forEach(t=>{t.classList.toggle("active",t.id===`panel-${e}`)}),e==="audio"&&a.romBytes&&a.romInspection&&a.audioDiscoveredForSha256!==a.romInspection.sha256&&$e()}function D(){const e=d("hex-inspector-view"),t=d("hex-jump-input");if(!a.romBytes||a.romBytes.length===0){e.textContent="Load a ROM to inspect bytes at any offset.",t.value="";return}const n=Math.max(0,a.romBytes.length-1),s=Math.max(0,Math.min(a.hexOffset,n))&-16;a.hexOffset=s,t.value=B(s,6);const i=Math.min(a.romBytes.length,s+he),o=[];for(let r=s;r<i;r+=16){const l=[];let u="";for(let p=0;p<16;p++){if(r+p<i){const b=a.romBytes[r+p];l.push(b.toString(16).toUpperCase().padStart(2,"0")),u+=b>=32&&b<=126?String.fromCharCode(b):"."}else l.push("  "),u+=" ";p===7&&l.push("")}o.push(`${B(r,8)}  ${l.join(" ")}  |${u}|`)}e.textContent=o.join(`
`)}function Re(e){if(!a.romBytes)return;let t=e>>>0;t>=134217728&&t<167772160&&(t=t-134217728),a.hexOffset=Math.max(0,Math.min(t,Math.max(0,a.romBytes.length-1))),Pe("assets"),D(),d("hex-inspector-card").scrollIntoView({behavior:"smooth",block:"nearest"})}function De(){a.audioDiscoveredForSha256=null,a.audioDiscovery=null,a.selectedAudioTrackIndex=null,a.audioMuteBits=0,a.audioSoloChannel=null,a.audioWavBytes=null,a.audioBlobUrl&&(URL.revokeObjectURL(a.audioBlobUrl),a.audioBlobUrl=null);const e=d("audio-bgm-player");e.pause(),e.removeAttribute("src"),e.load(),m("audio-notice","clear"),oe()}function je(){a.romBytes=null,a.romName="",a.romInspection=null,a.assetMap=null,a.assetDomain="all",a.assetSearch="",a.selectedAssetId=null,a.selectedPaletteId="",a.subPaletteIndex=0,a.subPaletteCount=1,a.tilesPerRow=0,a.replaceFileBytes=null,a.replaceFileName="",a.selectedTilesetId="",a.hexOffset=0,a.tableScan=null,a.selectedTable=null,a.activeSchemaJson="",a.activeCsvText="",a.modQueue=[],a.savBytes||(a.selectedSaveGameCode=a.saveDefs[0]?.game_code??"",W()),d("rom-file-input").value="",d("asset-search-input").value="",d("table-schema-textarea").value="",d("table-csv-textarea").value="",d("table-download-schema-btn").disabled=!0,d("table-decode-csv-btn").disabled=!0,d("table-patch-csv-btn").disabled=!0,m("inspector-notice","clear"),m("expand-notice","clear"),m("cnes-notice","clear"),m("asset-notice","clear"),m("asset-action-notice","clear"),m("table-notice","clear"),m("table-csv-notice","clear"),m("mod-studio-notice","clear"),De(),Fe(),R(),L(),D(),ie(),T(),q()}function Ce(e,t){a.romBytes=e,a.romName=t,a.assetMap=null,a.assetDomain="all",a.assetSearch="",a.selectedAssetId=null,a.selectedPaletteId="",a.subPaletteIndex=0,a.replaceFileBytes=null,a.replaceFileName="",a.selectedTilesetId="",a.hexOffset=0,a.tableScan=null,a.selectedTable=null,a.activeSchemaJson="",a.activeCsvText="",a.modQueue=[],d("asset-search-input").value="",d("table-schema-textarea").value="",d("table-csv-textarea").value="",d("table-download-schema-btn").disabled=!0,d("table-decode-csv-btn").disabled=!0,d("table-patch-csv-btn").disabled=!0,m("inspector-notice","clear"),m("asset-notice","clear"),m("asset-action-notice","clear"),m("table-notice","clear"),m("table-csv-notice","clear"),m("mod-studio-notice","clear"),De();try{a.romInspection=It(e),Fe();const n=a.romInspection.header.game_code;n&&a.saveDefs.some(i=>i.game_code===n)?(a.selectedSaveGameCode=n,W()):a.savBytes||(a.selectedSaveGameCode=a.saveDefs[0]?.game_code??"",W()),R(),L(),D(),ie(),T(),q();const s=a.romInspection.sha256;aa(s).then(i=>{a.romInspection?.sha256===s&&(a.modQueue=i?i.entries:[],T())}).catch(()=>{}),a.activeTab==="audio"&&$e()}catch(n){je(),m("inspector-notice","err",`ROM inspect failed for "${t}": ${String(n)}`)}}function Fe(){const e=d("inspector-empty"),t=d("inspector-body"),n=a.romInspection;if(!n){e.style.display="block",t.style.display="none";return}e.style.display="none",t.style.display="block";const s=n.header;d("inspector-badges").innerHTML=`
    <span class="badge ${n.checksum_ok?"badge-ok":"badge-err"}" data-testid="header-checksum-badge">
      Checksum ${n.checksum_ok?"VALID":"INVALID"} (0x${s.header_checksum.toString(16).toUpperCase().padStart(2,"0")})
    </span>
    <span class="badge ${s.has_nintendo_logo?"badge-ok":"badge-warn"}">
      Logo ${s.has_nintendo_logo?"OK":"Missing"}
    </span>
    ${n.has_save_definition?'<span class="badge badge-info">Save Def Available</span>':""}
  `,d("inspector-header-grid").innerHTML=`
    <div class="kv-item"><div class="kv-label">Title</div><div class="kv-value mono" data-testid="rom-title">${_(s.title||"(empty)")}</div></div>
    <div class="kv-item"><div class="kv-label">Game Code</div><div class="kv-value mono" data-testid="rom-game-code">${_(s.game_code)}</div></div>
    <div class="kv-item"><div class="kv-label">Maker Code</div><div class="kv-value mono" data-testid="rom-maker-code">${_(s.maker_code)}</div></div>
    <div class="kv-item"><div class="kv-label">ROM Size</div><div class="kv-value mono" data-testid="rom-size">${k(n.size)} (${n.size.toLocaleString()} B)</div></div>
    <div class="kv-item"><div class="kv-label">Header Family</div><div class="kv-value mono">${_(s.header_family)}</div></div>
    <div class="kv-item"><div class="kv-label">Version</div><div class="kv-value mono">v1.${s.software_version}</div></div>
    <div class="kv-item"><div class="kv-label">Entry Opcode</div><div class="kv-value mono">${B(s.entry_opcode)}</div></div>
    <div class="kv-item"><div class="kv-label">SHA-256</div><div class="kv-value mono" style="font-size:11px;">${_(n.sha256.slice(0,24))}...</div></div>
  `;const i=n.audio_engines.length>0?n.audio_engines.map(p=>`<div style="margin-bottom:6px;"><span class="badge badge-info">${_(p.label)}</span> <span class="mono muted">${_(p.detail??"")}</span></div>`).join(""):'<div class="muted">No known audio engine detected</div>',o=n.peripherals.length>0?n.peripherals.map(p=>`<span class="badge badge-warn" style="margin-right:6px;">${_(typeof p=="string"?p:JSON.stringify(p))}</span>`).join(""):'<span class="muted">None detected</span>',r=n.sdk_save_tags.length>0?n.sdk_save_tags.map(p=>`<span class="badge badge-ok" style="margin-right:6px;">${_(p.tag)} @ ${_(p.offset_hex)}</span>`).join(""):'<span class="muted">None detected</span>';d("inspector-engines").innerHTML=`
    <div style="margin-bottom:10px;"><div class="kv-label" style="margin-bottom:4px;">Audio Engines</div>${i}</div>
    <div style="margin-bottom:10px;"><div class="kv-label" style="margin-bottom:4px;">Peripherals</div>${o}</div>
    <div><div class="kv-label" style="margin-bottom:4px;">SDK Save Tags</div>${r}</div>
  `;const l=n.free_space,u=n.classic_nes;d("inspector-freespace").innerHTML=`
    <div class="kv-grid" style="margin-bottom:10px;">
      <div class="kv-item">
        <div class="kv-label">Trailing Padding</div>
        <div class="kv-value mono">${l.has_trailing_padding?`${k(l.padding_bytes)} (${_(l.kind??"pad")})`:"None"}</div>
      </div>
      <div class="kv-item">
        <div class="kv-label">Payload / Padding Offset</div>
        <div class="kv-value mono">${B(l.padding_offset)}</div>
      </div>
      <div class="kv-item">
        <div class="kv-label">Classic NES Code</div>
        <div class="kv-value mono">${u.is_classic_nes_code?"Yes (F***)":"No"}</div>
      </div>
      <div class="kv-item">
        <div class="kv-label">Classic NES Protected</div>
        <div class="kv-value mono">${u.protected?`Yes (${u.checks_detected.length} checks)`:"No"}</div>
      </div>
    </div>
  `}function te(){return a.assetMap?a.assetMap.entries.filter(Te):[]}function ye(){return a.assetMap?a.assetMap.entries.filter(e=>U(e)==="images"):[]}function ca(){if(!a.assetMap)return[];const e=a.assetSearch.trim().toLowerCase();return a.assetMap.entries.filter(t=>{if(a.assetDomain!=="all"&&U(t)!==a.assetDomain)return!1;if(!e)return!0;const n=t.offset!==void 0?B(t.offset).toLowerCase():"",s=(t.format_id??"").toLowerCase(),i=V(t).toLowerCase();return t.id.toLowerCase().includes(e)||n.includes(e)||s.includes(e)||i.includes(e)})}function la(){const e=d("asset-domain-tabs"),t=a.assetMap?.entries??[],n=new Map;n.set("all",t.length);for(const s of Ae)s.id!=="all"&&n.set(s.id,0);for(const s of t){const i=U(s);n.set(i,(n.get(i)??0)+1)}e.innerHTML=Ae.map(s=>`
      <button
        class="pill-btn ${a.assetDomain===s.id?"active":""}"
        data-domain="${s.id}"
        data-testid="asset-domain-${s.id}"
      >
        <span>${_(s.label)}</span>
        <span class="pill-count">${n.get(s.id)??0}</span>
      </button>
    `).join(""),e.querySelectorAll(".pill-btn").forEach(s=>{s.addEventListener("click",()=>{a.assetDomain=s.dataset.domain,R()})})}function Ue(){const e=d("palette-select"),t=te(),n=['<option value="">Grayscale (Default)</option>'];for(const s of t){const i=s.offset!==void 0?B(s.offset):"?";n.push(`<option value="${_(s.id)}" ${s.id===a.selectedPaletteId?"selected":""}>${_(s.id)} (${i}, ${s.size} B)</option>`)}e.innerHTML=n.join("")}function ze(){const e=d("tilemap-tileset-select"),t=ye();!a.selectedTilesetId&&t.length>0&&(a.selectedTilesetId=t[0].id);const n=['<option value="">Select Tileset...</option>'];for(const s of t){const i=s.offset!==void 0?B(s.offset):"?";n.push(`<option value="${_(s.id)}" ${s.id===a.selectedTilesetId?"selected":""}>${_(s.id)} (${i}, ${s.size} B)</option>`)}e.innerHTML=n.join("")}function _e(e){const t=Math.max(1,Math.ceil(e.length/32));a.subPaletteCount=t,a.subPaletteIndex>=t&&(a.subPaletteIndex=0);const n=d("subpalette-select"),s=[];for(let i=0;i<t;i++)s.push(`<option value="${i}" ${i===a.subPaletteIndex?"selected":""}>#${i} (bytes ${i*32}..${(i+1)*32})</option>`);n.innerHTML=s.join("")}function we(){if(!a.romBytes||!a.assetMap||!a.selectedPaletteId)return new Uint8Array(0);const e=a.assetMap.entries.find(t=>t.id===a.selectedPaletteId);if(!e||e.offset===void 0)return new Uint8Array(0);try{return xe(a.romBytes,e.offset,e.size,H(e))}catch{return new Uint8Array(0)}}function R(){la(),Ue(),ze();const e=ca(),t=e.slice(0,Me);d("asset-count-label").textContent=e.length>Me?`${t.length} / ${e.length} entries (filtered)`:`${e.length} entries`;const n=d("asset-table-body");if(t.length===0){n.innerHTML='<tr><td colspan="4" class="muted">No assets in this view. Load a ROM and click "Generate Asset Map".</td></tr>';return}n.innerHTML=t.map(s=>{const i=s.offset!==void 0?B(s.offset):"—",o=Ne(s),r=V(s)||s.mapping?.opaque_class||s.status,l=o?` <span class="badge badge-codec" title="Outer compression codec">${_(o)}</span>`:"";return`
        <tr class="clickable ${s.id===a.selectedAssetId?"selected":""}" data-asset-id="${_(s.id)}">
          <td class="mono">${_(s.id)}</td>
          <td class="mono">${i}</td>
          <td class="mono">${s.size} B</td>
          <td class="mono">${_(r)}${l}</td>
        </tr>
      `}).join(""),n.querySelectorAll("tr[data-asset-id]").forEach(s=>{s.addEventListener("click",()=>{const i=s.dataset.assetId??null;X(i)})})}function X(e){a.selectedAssetId=e;const t=a.assetMap?.entries.find(n=>n.id===e)??null;if(document.querySelectorAll("#asset-table-body tr").forEach(n=>{n.classList.toggle("selected",n.dataset.assetId===e)}),t){const n=Kt(t),s=te();n&&s.some(o=>o.id===n)?a.selectedPaletteId=n:!a.selectedPaletteId&&s.length>0&&!Te(t)&&(a.selectedPaletteId=s[0].id),a.subPaletteIndex=Yt(t);const i=Zt(t);a.tilesPerRow=i??0,d("tiles-per-row-select").value=["0","1","2","4","8","12","16","24","32"].includes(String(a.tilesPerRow))?String(a.tilesPerRow):"0",Ue(),ze(),t.offset!==void 0&&(a.hexOffset=t.offset,D())}L()}function ee(e,t,n,s){const i=d("asset-preview-canvas");i.width=t,i.height=n,i.style.width=`${t*s}px`,i.style.height=`${n*s}px`;const o=i.getContext("2d");if(!o)return;const r=new Uint8ClampedArray(e.byteLength);r.set(e);const l=new ImageData(r,t,n);o.putImageData(l,0,0)}function Je(){const e=a.assetMap?.entries.find(s=>s.id===a.selectedAssetId)??null;if(!e||!a.romBytes||e.offset===void 0)return;const t=a.assetMap?.entries.find(s=>s.id===a.selectedTilesetId)??null;if(!t||t.offset===void 0){m("asset-action-notice","err","Select a tileset asset to render composite tilemap.");return}const n=d("asset-preview-info");try{const s=we();_e(s);const i=qt(a.romBytes,e.offset,e.size,H(e),t.offset,t.size,H(t),s,a.subPaletteIndex,a.tilemapWidthTiles,a.tilemapIs8bpp);ee(i.rgba,i.width,i.height,a.zoom),n.textContent=`Composite Tilemap ${i.width}x${i.height}px (${a.zoom}x) | map=${e.id} + tiles=${t.id} | width=${a.tilemapWidthTiles} tiles | ${a.tilemapIs8bpp?"8bpp":"4bpp"}`,m("asset-action-notice","clear")}catch(s){m("asset-action-notice","err",`Composite render failed: ${String(s)}`)}}function L(){const e=d("asset-selected-meta"),t=d("asset-preview-info"),n=d("asset-extract-btn"),s=d("asset-replace-btn"),i=d("asset-replace-diff-btn"),o=d("asset-queue-mod-btn"),r=d("asset-preview-canvas"),l=d("tilemap-composite-controls"),u=d("schema-editor-panel"),p=a.assetMap?.entries.find(f=>f.id===a.selectedAssetId)??null;if(!p||!a.romBytes||p.offset===void 0){e.textContent="No asset selected",t.textContent="",n.disabled=!0,s.disabled=!0,i.disabled=!0,o.disabled=!0,l.style.display="none",u.style.display="none",r.width=1,r.height=1;return}e.textContent=`${p.id} @ ${B(p.offset)} (${p.size} B)`,n.disabled=!1;const b=!!a.replaceFileBytes;s.disabled=!b,i.disabled=!b,o.disabled=!b;const v=U(p),g=H(p);if(l.style.display=v==="tilemaps"?"flex":"none",ge(p)){u.style.display="block";try{const f=JSON.stringify(p.mapping?.params?.schema),y=Ht(a.romBytes,p.offset,p.size,f);d("schema-editor-textarea").value=JSON.stringify(y,null,2),t.textContent=`gba.data.schema (${y.schema_id}, ${y.claimed_bytes} claimed B)`,r.width=1,r.height=1,m("asset-action-notice","clear")}catch(f){t.textContent=`Schema decode failed: ${String(f)}`,m("asset-action-notice","err",`Schema preview failed: ${String(f)}`)}return}else u.style.display="none";try{if(v==="palettes"){const f=Lt(a.romBytes,p.offset,p.size,g);ee(f.rgba,f.width,f.height,a.zoom),t.textContent=`Palette: ${f.count} colors (${f.sub_palettes} sub-palettes), ${f.width}x${f.height}px`,m("asset-action-notice","clear")}else if(v==="tilemaps")if(a.selectedTilesetId)Je();else{const f=we();_e(f);const y=ke(a.romBytes,p.offset,p.size,g,f,a.subPaletteIndex,a.tilesPerRow);ee(y.rgba,y.width,y.height,a.zoom),t.textContent=`Raw Tilemap View ${y.width}x${y.height}px — select a Tileset above and click Render Composite.`}else if(v==="images"){const f=we();_e(f);const y=ke(a.romBytes,p.offset,p.size,g,f,a.subPaletteIndex,a.tilesPerRow);ee(y.rgba,y.width,y.height,a.zoom),t.textContent=`Rendered ${y.width}x${y.height}px (${a.zoom}x zoom) | format=${g} | sub-palette=#${a.subPaletteIndex} | tiles/row=${a.tilesPerRow===0?"Auto":a.tilesPerRow}`,m("asset-action-notice","clear")}else{const f=xe(a.romBytes,p.offset,p.size,g);r.width=1,r.height=1;const y=Array.from(f.slice(0,32)).map(S=>S.toString(16).toUpperCase().padStart(2,"0")).join(" ");t.textContent=`${v.toUpperCase()} (${f.length} B decoded) | Head: ${y}`,m("asset-action-notice","clear")}}catch(f){t.textContent=`Preview unavailable: ${String(f)}`}}function pa(e){if(e.length===0)return!0;let t=!0,n=!0;for(let s=0;s<e.length;s++)if(e[s]!==0&&(t=!1),e[s]!==255&&(n=!1),!t&&!n)return!1;return t||n}function Ge(e){const t=(typeof e.field_type=="string"?e.field_type:JSON.stringify(e.field_type)).toLowerCase(),n=t.includes("bytes")||t.includes("opaque"),s=t.includes("string")||t.includes("text"),i=!n&&!s&&(t.includes("u8")||t.includes("u16")||t.includes("u32")||t.includes("i8")||t.includes("i16")||t.includes("i32")||t.includes("int")||t.includes("uint"));let o,r;if(i&&(t.includes("u8")?(o=0,r=255):t.includes("u16")?(o=0,r=65535):t.includes("u32")?(o=0,r=4294967295):t.includes("i8")?(o=-128,r=127):t.includes("i16")?(o=-32768,r=32767):t.includes("i32")&&(o=-2147483648,r=2147483647)),e.constraint&&typeof e.constraint=="object"){const l=e.constraint;if(typeof l.min=="number"&&Number.isFinite(l.min)&&(o=l.min),typeof l.max=="number"&&Number.isFinite(l.max)&&(r=l.max),typeof l.minimum=="number"&&Number.isFinite(l.minimum)&&(o=l.minimum),typeof l.maximum=="number"&&Number.isFinite(l.maximum)&&(r=l.maximum),l.Range&&typeof l.Range=="object"){const u=l.Range;typeof u.min=="number"&&Number.isFinite(u.min)&&(o=u.min),typeof u.max=="number"&&Number.isFinite(u.max)&&(r=u.max)}}return{isNumeric:i,isBytes:n,min:o,max:r}}function W(){const e=d("save-def-select"),t=a.saveSearch.trim().toLowerCase(),s=(t?a.saveDefs.filter(i=>i.game_code.toLowerCase().includes(t)||i.title.toLowerCase().includes(t)||i.id.toLowerCase().includes(t)):a.saveDefs).slice(0,300);if(a.selectedSaveGameCode&&!s.some(i=>i.game_code===a.selectedSaveGameCode)){const i=a.saveDefs.find(o=>o.game_code===a.selectedSaveGameCode);i&&s.unshift(i)}e.innerHTML=s.map(i=>`<option value="${_(i.game_code)}" ${i.game_code===a.selectedSaveGameCode?"selected":""}>[${_(i.game_code)}] ${_(i.title)} (${_(i.media)}, ${i.field_count} fields)</option>`).join(""),!a.selectedSaveGameCode&&s.length>0&&(a.selectedSaveGameCode=s[0].game_code,e.value=a.selectedSaveGameCode),d("save-export-schema-btn").disabled=!a.selectedSaveGameCode}function fe(){if(!(!a.savBytes||!a.selectedSaveGameCode))try{a.savInspection=Le(a.savBytes,a.selectedSaveGameCode),a.savPendingEdits.clear(),ae(),m("save-notice","clear")}catch(e){m("save-notice","err",`Inspect save failed: ${String(e)}`)}}function ua(e){if(e==null)return"";if(typeof e=="number")return Number.isFinite(e)?String(e):"0";if(typeof e=="object"){if(Array.isArray(e))return e.map(s=>{const i=Number(s);return(Number.isFinite(i)?i&255:0).toString(16).toUpperCase().padStart(2,"0")}).join("");const t=e;if(typeof t.kind=="string"&&"value"in t){const s=t.value;if(Array.isArray(s))return s.map(i=>{const o=Number(i);return(Number.isFinite(o)?o&255:0).toString(16).toUpperCase().padStart(2,"0")}).join("");if(typeof s=="number")return Number.isFinite(s)?String(s):"0";if(typeof s=="string"||typeof s=="boolean")return String(s)}const n=Object.keys(t);if(n.length===1){const s=t[n[0]];if(Array.isArray(s)&&n[0].toLowerCase().includes("byte"))return s.map(i=>{const o=Number(i);return(Number.isFinite(o)?o&255:0).toString(16).toUpperCase().padStart(2,"0")}).join("");if(typeof s=="number")return Number.isFinite(s)?String(s):"0";if(typeof s=="string"||typeof s=="boolean")return String(s)}return typeof t.raw=="number"&&Number.isFinite(t.raw)?String(t.raw):JSON.stringify(e)}return String(e)}function ma(e,t){const n=e.trim(),s=Ge(t);if(s.isBytes){const o=n.replace(/^(0x|hex:)/i,"").replace(/[\s:_-]+/g,"");if(o.length===0||o.length%2!==0||!/^[0-9a-fA-F]+$/.test(o))throw new Error(`Invalid hex value for bytes field "${t.name}": "${e}"`);return o}if(s.isNumeric){if(!/^-?\d+$/.test(n)&&!/^0x[0-9a-f]+$/i.test(n))throw new Error(`Field "${t.name}" expects an integer value, got "${e}"`);const o=/^0x/i.test(n)?parseInt(n,16):Number(n);if(!Number.isSafeInteger(o))throw new Error(`Field "${t.name}" value "${e}" is not a valid integer`);if(s.min!==void 0&&o<s.min)throw new Error(`Field "${t.name}" value ${o} is below minimum ${s.min}`);if(s.max!==void 0&&o>s.max)throw new Error(`Field "${t.name}" value ${o} exceeds maximum ${s.max}`);return o}const i=(typeof t.field_type=="string"?t.field_type:JSON.stringify(t.field_type)).toLowerCase();if(i.includes("string")||i.includes("text"))return e;if(n==="true")return!0;if(n==="false")return!1;if(/^-?\d+$/.test(n)){const o=Number(n);if(Number.isSafeInteger(o))return o}return/^0x[0-9a-f]+$/i.test(n)?parseInt(n,16):e}function ae(){const e=d("save-status-badges"),t=d("save-field-count"),n=d("save-fields-body"),s=d("save-fix-checksums-btn"),i=d("save-apply-btn"),o=d("save-clear-btn"),r=a.savInspection;if(!r){e.innerHTML="",t.textContent="0 fields",n.innerHTML='<tr><td colspan="6" class="muted">Select a game definition and upload a .sav file to inspect &amp; edit fields.</td></tr>',s.disabled=!0,i.disabled=!0,o.disabled=!a.savBytes;return}s.disabled=!1,i.disabled=!1,o.disabled=!1;const l=r.checksums.filter(p=>p.valid===!0||p.ok===!0).length,u=r.magics.filter(p=>p.valid===!0||p.ok===!0).length;if(e.innerHTML=`
    <span class="badge badge-info">${_(r.media)}</span>
    <span class="badge ${r.size_matches?"badge-ok":"badge-warn"}">Size ${r.actual_size} / ${r.size_bytes} B</span>
    <span class="badge ${r.valid?"badge-ok":"badge-err"}" data-testid="save-valid-badge">${r.valid?"VALID":"INVALID"}</span>
    <span class="badge ${u===r.magics.length?"badge-ok":"badge-warn"}">Magics ${u}/${r.magics.length}</span>
    <span class="badge ${l===r.checksums.length?"badge-ok":"badge-err"}" data-testid="save-checksum-badge">Checksums ${l}/${r.checksums.length}</span>
  `,t.textContent=`${r.fields.length} fields`,r.fields.length===0){n.innerHTML='<tr><td colspan="6" class="muted">No mapped fields in this save definition.</td></tr>';return}n.innerHTML=r.fields.map(p=>{const b=a.savPendingEdits.has(p.name)?a.savPendingEdits.get(p.name):ua(p.value),v=b==="NaN"?"0":b,g=typeof p.field_type=="string"?p.field_type:JSON.stringify(p.field_type),f=Ge(p),y=f.isNumeric?"number":"text",S=f.min!==void 0?` min="${f.min}"`:"",A=f.max!==void 0?` max="${f.max}"`:"",E=f.isNumeric?' step="1"':"",O=f.isBytes?' placeholder="HEX bytes e.g. 0A1B"':"";return`
        <tr>
          <td class="mono">${_(p.name)}</td>
          <td class="mono">${B(p.offset,4)}</td>
          <td class="mono">${p.size} B</td>
          <td class="mono muted">${_(g)}</td>
          <td class="mono muted">${_(p.copy_group??"—")}</td>
          <td>
            <input
              type="${y}"${E}${S}${A}${O}
              class="mono save-field-input"
              data-field-name="${_(p.name)}"
              data-testid="save-field-${_(p.name)}"
              value="${_(v)}"
              style="width:100%;min-width:120px;"
            />
          </td>
        </tr>
      `}).join(""),n.querySelectorAll(".save-field-input").forEach(p=>{p.addEventListener("input",()=>{const b=p.dataset.fieldName;b&&a.savPendingEdits.set(b,p.value)})})}function ie(){const e=d("tables-list-body"),t=d("table-count-label"),n=a.tableScan;if(!n){t.textContent="0 tables",e.innerHTML='<tr><td colspan="6" class="muted">Load a ROM and click "Scan Loaded ROM" to discover pointer &amp; record tables.</td></tr>';return}const s=[];for(const o of n.pointer_tables){const r=134217728+o.min_target_offset>>>0;s.push(`
      <tr>
        <td><span class="badge badge-info">pointer</span></td>
        <td class="mono">
          <button class="jump-offset-btn" data-jump-offset="${o.offset}" data-testid="table-jump-offset" title="Jump to table in Hex Inspector">${_(o.offset_hex)}</button>
        </td>
        <td class="mono">${o.entries}</td>
        <td class="mono">4 B</td>
        <td class="mono muted">
          align4=${o.aligned4_percent}% →
          <button class="jump-offset-btn" data-jump-offset="${r}" data-testid="table-jump-target" title="Jump to pointer target in Hex Inspector">${B(r,8)}</button>
        </td>
        <td>
          <button
            class="btn btn-sm table-export-btn"
            data-kind="pointer"
            data-offset="${o.offset}"
            data-count="${o.entries}"
            data-stride="0"
          >Export Schema</button>
        </td>
      </tr>
    `)}for(const o of n.record_tables)s.push(`
      <tr>
        <td><span class="badge badge-ok">record</span></td>
        <td class="mono">
          <button class="jump-offset-btn" data-jump-offset="${o.offset}" data-testid="table-jump-offset" title="Jump to table in Hex Inspector">${_(o.offset_hex)}</button>
        </td>
        <td class="mono">${o.count}</td>
        <td class="mono">${o.stride} B</td>
        <td class="mono muted">H=${o.overall_entropy} drop=${o.entropy_drop}</td>
        <td>
          <button
            class="btn btn-sm table-export-btn"
            data-kind="record"
            data-offset="${o.offset}"
            data-count="${o.count}"
            data-stride="${o.stride}"
          >Export Schema</button>
        </td>
      </tr>
    `);const i=n.pointer_tables.length+n.record_tables.length;if(t.textContent=`${i} tables (${n.total_pointer_tables} ptr, ${n.total_record_tables} rec)`,s.length===0){e.innerHTML='<tr><td colspan="6" class="muted">No tables discovered with current settings.</td></tr>';return}e.innerHTML=s.join(""),e.querySelectorAll(".jump-offset-btn").forEach(o=>{o.addEventListener("click",()=>{const r=Number(o.dataset.jumpOffset);Number.isFinite(r)&&Re(r)})}),e.querySelectorAll(".table-export-btn").forEach(o=>{o.addEventListener("click",()=>{if(!a.romBytes)return;const r=o.dataset.kind,l=Number(o.dataset.offset),u=Number(o.dataset.count),p=Number(o.dataset.stride);try{const b=zt(a.romBytes,l,u,p,r);a.selectedTable={kind:r,offset:l,count:u,stride:p},a.activeSchemaJson=b,d("table-schema-textarea").value=b,d("table-download-schema-btn").disabled=!1,d("table-decode-csv-btn").disabled=!1,m("table-csv-notice","ok",`Exported ${r} table schema at ${B(l)} (${u} entries).`)}catch(b){m("table-csv-notice","err",`Export schema failed: ${String(b)}`)}})})}function He(){return{schema:"gbakit.mod-project/1",romSha256:a.romInspection?.sha256??"",romTitle:a.romInspection?.header.title??"",romGameCode:a.romInspection?.header.game_code??"",entries:[...a.modQueue],updatedAt:new Date().toISOString()}}async function se(){if(a.romInspection?.sha256)try{a.modQueue.length===0?await sa(a.romInspection.sha256):await ta(He())}catch{}}function Ee(e){const t=a.modQueue.findIndex(n=>n.id===e.id);t>=0?a.modQueue[t]=e:a.modQueue.push(e),T(),se()}function T(){const e=d("mod-studio-count"),t=d("mod-studio-body"),n=a.modQueue.length>0,s=!!(a.romBytes&&a.romInspection);if(e.textContent=`${a.modQueue.length} queued`,d("mod-export-json-btn").disabled=!n||!s,d("mod-clear-btn").disabled=!n,d("mod-build-patch-btn").disabled=!n||!s,d("mod-build-rom-btn").disabled=!n||!s,!n){t.innerHTML='<tr><td colspan="6" class="muted">No queued mods for this ROM. Queue edits from Asset Browser or import a .gbakit-mod.json file.</td></tr>';return}t.innerHTML=a.modQueue.map(i=>`
      <tr data-mod-id="${_(i.id)}">
        <td class="mono">${_(i.id)}</td>
        <td><span class="badge ${i.kind==="schema-json"?"badge-ok":"badge-info"}">${_(i.kind)}</span></td>
        <td class="mono">${B(i.offset,6)}</td>
        <td class="mono">${i.capacity} B</td>
        <td class="mono">${i.allowRelocate?"yes":"no"}</td>
        <td>
          <button class="btn btn-sm btn-danger mod-remove-btn" data-mod-id="${_(i.id)}">Remove</button>
        </td>
      </tr>
    `).join(""),t.querySelectorAll(".mod-remove-btn").forEach(i=>{i.addEventListener("click",()=>{const o=i.dataset.modId;a.modQueue=a.modQueue.filter(r=>r.id!==o),T(),se()})})}function Ie(){if(!a.romBytes)throw new Error("No ROM loaded");let e=new Uint8Array(a.romBytes);for(const t of a.modQueue)if(t.kind==="asset-bytes"){if(!t.bytesBase64)throw new Error(`Mod "${t.id}" missing bytesBase64`);const n=ia(t.bytesBase64);e=Oe(e,t.offset,t.capacity,n,t.allowRelocate).rom}else if(t.kind==="schema-json"){if(!t.schemaJson||!t.editsJson)throw new Error(`Schema mod "${t.id}" missing schemaJson or editsJson`);e=ve(e,t.offset,t.capacity,t.schemaJson,t.editsJson)}return e}function ba(){return a.audioSoloChannel!==null?~(1<<a.audioSoloChannel)&255:a.audioMuteBits&255}function $e(){if(!(!a.romBytes||!a.romInspection))try{a.audioDiscovery=Wt(a.romBytes),a.audioDiscoveredForSha256=a.romInspection.sha256,a.selectedAudioTrackIndex=a.audioDiscovery.tracks.length>0?a.audioDiscovery.tracks[0].index:null,oe(),a.audioDiscovery.tracks.length>0?m("audio-notice","info",`Discovered ${a.audioDiscovery.tracks.length} playable track(s). Select a track and click Render Track WAV.`):m("audio-notice","info","No playable M4A songs or DirectSound PCM samples discovered in this ROM.")}catch(e){m("audio-notice","err",`Audio discovery failed: ${String(e)}`)}}function ne(){const e=d("audio-channel-mixer"),t=[];for(let n=0;n<8;n++){const s=(a.audioMuteBits&1<<n)!==0,i=a.audioSoloChannel===n;t.push(`
      <div class="channel-strip">
        <div class="channel-strip-label">Channel ${n}</div>
        <div class="channel-strip-btns">
          <button class="btn btn-sm ${s?"btn-toggle-active":""}" data-audio-mute="${n}" data-testid="audio-mute-ch-${n}">M</button>
          <button class="btn btn-sm ${i?"btn-solo-active":""}" data-audio-solo="${n}" data-testid="audio-solo-ch-${n}">S</button>
        </div>
      </div>
    `)}e.innerHTML=t.join(""),e.querySelectorAll("[data-audio-mute]").forEach(n=>{n.addEventListener("click",()=>{const s=Number(n.dataset.audioMute);a.audioMuteBits^=1<<s,a.audioSoloChannel===s&&(a.audioSoloChannel=null),ne()})}),e.querySelectorAll("[data-audio-solo]").forEach(n=>{n.addEventListener("click",()=>{const s=Number(n.dataset.audioSolo);a.audioSoloChannel=a.audioSoloChannel===s?null:s,ne()})})}function oe(){const e=d("audio-engines-summary"),t=d("audio-track-count"),n=d("audio-tracks-body"),s=d("audio-render-btn"),i=d("audio-download-wav-btn");ne();const o=a.audioDiscovery;if(!o){e.innerHTML='<span class="muted">Load a ROM and visit this tab to lazily discover audio engines and tracks.</span>',t.textContent="0 tracks",n.innerHTML='<tr><td colspan="5" class="muted">No audio scan performed yet.</td></tr>',s.disabled=!0,i.disabled=!a.audioWavBytes;return}if(e.innerHTML=o.engines.length>0?o.engines.map(r=>`<span class="badge badge-info">${_(r.label)}</span> <span class="mono muted">${_(r.detail??"")}</span>`).join(" "):'<span class="muted">No named engine banner detected (scanned raw DirectSound chains)</span>',t.textContent=`${o.tracks.length} tracks`,s.disabled=a.selectedAudioTrackIndex===null,i.disabled=!a.audioWavBytes,o.tracks.length===0){n.innerHTML='<tr><td colspan="5" class="muted">No playable tracks found.</td></tr>';return}n.innerHTML=o.tracks.map(r=>`
        <tr class="clickable ${r.index===a.selectedAudioTrackIndex?"selected":""}" data-track-index="${r.index}">
          <td class="mono">${r.index}</td>
          <td class="mono">${_(r.name)}</td>
          <td><span class="badge badge-info">${_(r.engine)}</span></td>
          <td class="mono">${r.channels}</td>
          <td class="mono">${B(r.offset,6)}</td>
        </tr>
      `).join(""),n.querySelectorAll("tr[data-track-index]").forEach(r=>{r.addEventListener("click",()=>{a.selectedAudioTrackIndex=Number(r.dataset.trackIndex),oe()})})}function fa(){if(!(!a.romBytes||a.selectedAudioTrackIndex===null))try{const e=ba(),t=Vt(a.romBytes,a.selectedAudioTrackIndex,a.audioDurationSec,e);a.audioWavBytes=t,a.audioBlobUrl&&URL.revokeObjectURL(a.audioBlobUrl);const n=new Uint8Array(t.byteLength);n.set(t);const s=new Blob([n],{type:"audio/wav"});a.audioBlobUrl=URL.createObjectURL(s);const i=d("audio-bgm-player");i.src=a.audioBlobUrl,i.load(),d("audio-download-wav-btn").disabled=!1,m("audio-notice","ok",`Rendered Track #${a.selectedAudioTrackIndex} (${k(t.length)}, ${a.audioDurationSec}s, muteMask=0x${e.toString(16).toUpperCase().padStart(2,"0")}).`)}catch(e){m("audio-notice","err",`Audio render failed: ${String(e)}`)}}function va(){document.querySelectorAll(".nav-tab").forEach(e=>{e.addEventListener("click",()=>{const t=e.dataset.tab;Pe(t)})}),j(d("rom-dropzone"),d("rom-file-input"),async e=>{const t=await P(e);Ce(t,e.name)}),d("clear-rom-btn").addEventListener("click",()=>{je()}),d("expand-rom-btn").addEventListener("click",()=>{if(!a.romBytes)return;const e=Number(d("expand-size-select").value),t=Number(d("expand-fill-select").value),n=d("expand-load-checkbox").checked;try{const s=Dt(a.romBytes,e,t,!1),i=a.romName.replace(/\.gba$/i,"")+`_expanded_${s.report.expanded_size}.gba`;M(s.rom,i),m("expand-notice","ok",`Expanded ${k(s.report.original_size)} → ${k(s.report.expanded_size)} (+${k(s.report.added_bytes)} free space at ${B(s.report.free_space_start)}).`),n&&Ce(s.rom,i)}catch(s){m("expand-notice","err",`Expand failed: ${String(s)}`)}}),d("cnes-unlock-btn").addEventListener("click",()=>{if(!a.romBytes)return;const e=d("cnes-mirror-only").checked,t=d("cnes-output-mode").value==="ips";try{const n=jt(a.romBytes,e,t),s=a.romName.replace(/\.gba$/i,"")||"rom",i=t?`${s}_unlock.ips`:`${s}_unlocked.gba`;M(n.bytes,i);const o=Array.isArray(n.report.checks_patched)?n.report.checks_patched.length:0;m("cnes-notice","ok",`Generated ${i} (${k(n.bytes.length)}, ${o} check(s) patched).`)}catch(n){m("cnes-notice","err",`Classic NES unlock: ${String(n)}`)}}),d("scan-assets-btn").addEventListener("click",()=>{if(!a.romBytes){m("asset-notice","err","Load a GBA ROM first.");return}try{a.assetMap=Ot(a.romBytes),a.selectedAssetId=null;const e=te();a.selectedPaletteId=e.length>0?e[0].id:"";const t=ye();a.selectedTilesetId=t.length>0?t[0].id:"",R();const n=a.assetMap.entries.find(s=>U(s)==="images");n?X(n.id):a.assetMap.entries.length>0&&X(a.assetMap.entries[0].id),m("asset-notice","ok",`Discovered ${a.assetMap.entries.length} asset entries (${e.length} palettes).`)}catch(e){m("asset-notice","err",`Asset map generation failed: ${String(e)}`)}}),d("import-asset-map-input").addEventListener("change",async e=>{const t=e.target,n=t.files?.[0];if(n)try{const s=await n.text();let i;try{i=JSON.parse(s)}catch(u){throw new Error(`Malformed Asset Map JSON: ${String(u)}`)}if(!i||typeof i!="object"||Array.isArray(i))throw new Error("Invalid Asset Map JSON: root must be an object");const o=i;if(o.schema!=="formatkit.asset-map.v1"||!Array.isArray(o.entries))throw new Error('Invalid Asset Map JSON: expected schema "formatkit.asset-map.v1" with entries[]');a.assetMap=o,a.selectedAssetId=null;const r=te();a.selectedPaletteId=r.length>0?r[0].id:"";const l=ye();a.selectedTilesetId=l.length>0?l[0].id:"",R(),a.assetMap.entries.length>0?X(a.assetMap.entries[0].id):L(),m("asset-notice","ok",`Imported Asset Map "${n.name}" (${a.assetMap.entries.length} entries).`)}catch(s){m("asset-notice","err",String(s))}finally{t.value=""}}),d("asset-search-input").addEventListener("input",e=>{a.assetSearch=e.target.value,R()}),d("palette-select").addEventListener("change",e=>{a.selectedPaletteId=e.target.value,a.subPaletteIndex=0,L()}),d("subpalette-select").addEventListener("change",e=>{a.subPaletteIndex=Number(e.target.value),L()}),d("tiles-per-row-select").addEventListener("change",e=>{a.tilesPerRow=Number(e.target.value),L()}),d("zoom-select").addEventListener("change",e=>{a.zoom=Number(e.target.value),L()}),d("tilemap-tileset-select").addEventListener("change",e=>{a.selectedTilesetId=e.target.value}),d("tilemap-width-select").addEventListener("change",e=>{a.tilemapWidthTiles=Number(e.target.value)||32}),d("tilemap-8bpp-checkbox").addEventListener("change",e=>{a.tilemapIs8bpp=e.target.checked}),d("tilemap-render-composite-btn").addEventListener("click",()=>{Je()}),d("hex-jump-btn").addEventListener("click",()=>{if(!a.romBytes)return;const e=d("hex-jump-input").value.trim(),t=(/^0x/i.test(e),parseInt(e,16));!Number.isFinite(t)||t<0||Re(t)}),d("hex-prev-btn").addEventListener("click",()=>{a.romBytes&&(a.hexOffset=Math.max(0,a.hexOffset-he),D())}),d("hex-next-btn").addEventListener("click",()=>{a.romBytes&&(a.hexOffset=Math.min(Math.max(0,a.romBytes.length-16),a.hexOffset+he),D())}),d("schema-patch-btn").addEventListener("click",()=>{const e=a.assetMap?.entries.find(s=>s.id===a.selectedAssetId)??null;if(!e||!a.romBytes||e.offset===void 0||!ge(e))return;const t=JSON.stringify(e.mapping?.params?.schema),n=d("schema-editor-textarea").value;try{const s=ve(a.romBytes,e.offset,e.size,t,n),i=(a.romName.replace(/\.gba$/i,"")||"rom")+`_${e.id}_schema.gba`;M(s,i),m("asset-action-notice","ok",`Patched schema asset ${e.id} → ${i}.`)}catch(s){m("asset-action-notice","err",`Schema patch failed: ${String(s)}`)}}),d("schema-queue-mod-btn").addEventListener("click",()=>{const e=a.assetMap?.entries.find(s=>s.id===a.selectedAssetId)??null;if(!e||!a.romBytes||e.offset===void 0||!ge(e))return;const t=JSON.stringify(e.mapping?.params?.schema),n=d("schema-editor-textarea").value;try{ve(a.romBytes,e.offset,e.size,t,n),Ee({id:e.id,kind:"schema-json",label:`${e.id} (schema)`,offset:e.offset,capacity:e.size,allowRelocate:!1,schemaJson:t,editsJson:n,createdAt:new Date().toISOString()}),m("asset-action-notice","ok",`Queued schema edit "${e.id}" into Mod Studio.`)}catch(s){m("asset-action-notice","err",`Schema validation failed: ${String(s)}`)}}),d("asset-extract-btn").addEventListener("click",()=>{const e=a.assetMap?.entries.find(t=>t.id===a.selectedAssetId);if(!(!e||!a.romBytes||e.offset===void 0))try{const t=xe(a.romBytes,e.offset,e.size,H(e));M(t,`${e.id}.bin`),m("asset-action-notice","ok",`Extracted ${e.id}.bin (${t.length} B).`)}catch(t){m("asset-action-notice","err",`Extract failed: ${String(t)}`)}}),d("asset-replace-input").addEventListener("change",async e=>{const t=e.target.files?.[0];if(!t)return;a.replaceFileBytes=await P(t),a.replaceFileName=t.name;const n=!!a.selectedAssetId;d("asset-replace-btn").disabled=!n,d("asset-replace-diff-btn").disabled=!n,d("asset-queue-mod-btn").disabled=!n,m("asset-action-notice","info",`Loaded replacement: ${t.name} (${a.replaceFileBytes.length} B).`)}),d("asset-replace-btn").addEventListener("click",()=>{const e=a.assetMap?.entries.find(s=>s.id===a.selectedAssetId);if(!e||!a.romBytes||e.offset===void 0||!a.replaceFileBytes)return;const t=d("asset-allow-relocate").checked,n=e.reserved_capacity??e.size;try{const s=Oe(a.romBytes,e.offset,n,a.replaceFileBytes,t),i=(a.romName.replace(/\.gba$/i,"")||"rom")+`_${e.id}_replaced.gba`;M(s.rom,i),m("asset-action-notice","ok",`Replaced ${e.id} → ${B(s.new_offset)} (relocated=${s.relocated}, patched_pointers=${s.patched_pointers}).`)}catch(s){m("asset-action-notice","err",`Replace failed: ${String(s)}`)}}),d("asset-replace-diff-btn").addEventListener("click",()=>{const e=a.assetMap?.entries.find(i=>i.id===a.selectedAssetId);if(!e||!a.romBytes||e.offset===void 0||!a.replaceFileBytes)return;const t=d("asset-allow-relocate").checked,n=e.reserved_capacity??e.size,s=d("asset-patch-format").value;try{const i=Qt(a.romBytes,e.offset,n,a.replaceFileBytes,t,s),o=`${a.romName.replace(/\.gba$/i,"")||"rom"}_${e.id}.${s}`;M(i.patch,o),m("asset-action-notice","ok",`Exported ${s.toUpperCase()} patch ${o} (${i.patch.length} B, relocated=${i.relocated}, patched_pointers=${i.patched_pointers}).`)}catch(i){m("asset-action-notice","err",`Patch export failed: ${String(i)}`)}}),d("asset-queue-mod-btn").addEventListener("click",()=>{const e=a.assetMap?.entries.find(s=>s.id===a.selectedAssetId);if(!e||!a.romBytes||e.offset===void 0||!a.replaceFileBytes)return;const t=d("asset-allow-relocate").checked,n=e.reserved_capacity??e.size;Ee({id:e.id,kind:"asset-bytes",label:`${e.id} (${a.replaceFileName||"replacement"})`,offset:e.offset,capacity:n,allowRelocate:t,bytesBase64:na(a.replaceFileBytes),createdAt:new Date().toISOString()}),m("asset-action-notice","ok",`Queued "${e.id}" (${a.replaceFileBytes.length} B) into Mod Studio.`)}),d("save-search-input").addEventListener("input",e=>{a.saveSearch=e.target.value,W()}),d("save-def-select").addEventListener("change",e=>{a.selectedSaveGameCode=e.target.value,d("save-export-schema-btn").disabled=!a.selectedSaveGameCode,a.savBytes&&fe()}),j(d("sav-dropzone"),d("sav-file-input"),async e=>{const t=await P(e);if(pa(t)){m("save-notice","err",`Refused blank save file "${e.name}" (all 0x00 / 0xFF bytes). Existing save buffer preserved.`);return}if(!a.selectedSaveGameCode){m("save-notice","err","Select a save definition before uploading a .sav file.");return}try{const n=Le(t,a.selectedSaveGameCode);a.savBytes=t,a.savName=e.name,a.savInspection=n,a.savPendingEdits.clear(),ae(),q(),m("save-notice","clear")}catch(n){m("save-notice","err",`Inspect save failed for "${e.name}": ${String(n)}. Existing save buffer preserved.`)}}),d("save-clear-btn").addEventListener("click",()=>{a.savBytes=null,a.savName="",a.savInspection=null,a.savPendingEdits.clear(),d("sav-file-input").value="",ae(),q(),m("save-notice","clear")}),d("save-fix-checksums-btn").addEventListener("click",()=>{if(!(!a.savBytes||!a.selectedSaveGameCode))try{const e=Pt(a.savBytes,a.selectedSaveGameCode);a.savBytes=e,fe(),m("save-notice","ok",`Checksums repaired for ${a.selectedSaveGameCode}.`)}catch(e){m("save-notice","err",`Fix checksums failed: ${String(e)}`)}}),d("save-apply-btn").addEventListener("click",()=>{if(!(!a.savBytes||!a.selectedSaveGameCode||!a.savInspection))try{const e={};for(const[s,i]of a.savPendingEdits.entries()){const o=a.savInspection.fields.find(r=>r.name===s);o&&(e[s]=ma(i,o))}const t=Tt(a.savBytes,a.selectedSaveGameCode,e);a.savBytes=t;const n=(a.savName.replace(/\.sav$/i,"")||a.selectedSaveGameCode)+"_edited.sav";M(t,n),fe(),m("save-notice","ok",`Patched ${Object.keys(e).length} field(s) & re-signed checksums → ${n}.`)}catch(e){m("save-notice","err",`Patch save failed: ${String(e)}`)}}),d("save-export-schema-btn").addEventListener("click",()=>{if(a.selectedSaveGameCode)try{const e=Rt(a.selectedSaveGameCode);be(e,`${a.selectedSaveGameCode.toLowerCase()}.schema.json`,"application/json"),m("save-notice","ok",`Exported formatkit.schema/1 JSON for ${a.selectedSaveGameCode}.`)}catch(e){m("save-notice","err",`Export schema failed: ${String(e)}`)}}),d("table-scan-btn").addEventListener("click",()=>{if(!a.romBytes){m("table-notice","err","Load a GBA ROM first.");return}const e=d("table-scan-kind").value,t=Number(d("table-min-entries").value)||4;try{a.tableScan=Ut(a.romBytes,e,t,100),ie(),m("table-notice","ok",`Found ${a.tableScan.total_pointer_tables} pointer table(s) and ${a.tableScan.total_record_tables} record table(s).`)}catch(n){m("table-notice","err",`Table scan failed: ${String(n)}`)}}),d("table-schema-textarea").addEventListener("input",()=>{const e=d("table-schema-textarea").value.trim().length>0;d("table-download-schema-btn").disabled=!e,d("table-decode-csv-btn").disabled=!e||!a.romBytes}),d("table-download-schema-btn").addEventListener("click",()=>{const e=d("table-schema-textarea").value.trim();if(!e)return;const t=a.selectedTable?B(a.selectedTable.offset):"table";be(e,`table_${t}.schema.json`,"application/json")}),d("table-decode-csv-btn").addEventListener("click",()=>{if(!a.romBytes)return;const e=d("table-schema-textarea").value.trim();if(!e){m("table-csv-notice","err","Export or paste a formatkit.schema/1 JSON first.");return}try{const t=Jt(a.romBytes,e);a.activeCsvText=t,d("table-csv-textarea").value=t,d("table-patch-csv-btn").disabled=!1;const n=t.trim().split(/\r?\n/).length;m("table-csv-notice","ok",`Decoded ${Math.max(0,n-1)} CSV row(s).`)}catch(t){m("table-csv-notice","err",`CSV decode failed: ${String(t)}`)}}),d("table-patch-csv-btn").addEventListener("click",()=>{if(!a.romBytes)return;const e=d("table-schema-textarea").value.trim(),t=d("table-csv-textarea").value;try{const n=Gt(a.romBytes,e,t),s=(a.romName.replace(/\.gba$/i,"")||"rom")+"_csv_patched.gba";M(n,s),m("table-csv-notice","ok",`Patched ROM from CSV (${k(n.length)}) → ${s}.`)}catch(n){m("table-csv-notice","err",`CSV patch failed: ${String(n)}`)}}),j(d("patch-apply-orig-drop"),d("patch-apply-orig-input"),async e=>{a.patchApplyOrigBytes=await P(e),a.patchApplyOrigName=e.name,d("patch-apply-orig-label").textContent=`${e.name} (${k(a.patchApplyOrigBytes.length)})`}),j(d("patch-apply-patch-drop"),d("patch-apply-patch-input"),async e=>{a.patchApplyPatchBytes=await P(e),a.patchApplyPatchName=e.name,d("patch-apply-patch-label").textContent=`${e.name} (${k(a.patchApplyPatchBytes.length)})`}),d("patch-apply-use-loaded-btn").addEventListener("click",()=>{if(!a.romBytes){m("patch-apply-notice","err","No ROM currently loaded.");return}a.patchApplyOrigBytes=a.romBytes,a.patchApplyOrigName=a.romName,d("patch-apply-orig-label").textContent=`${a.romName} (${k(a.romBytes.length)})`}),d("patch-apply-btn").addEventListener("click",()=>{if(!a.patchApplyOrigBytes||!a.patchApplyPatchBytes){m("patch-apply-notice","err","Load both an Original ROM and a Patch file.");return}try{const e=Ft(a.patchApplyOrigBytes,a.patchApplyPatchBytes),t=(a.patchApplyOrigName.replace(/\.gba$/i,"")||"rom")+"_patched.gba";M(e,t),m("patch-apply-notice","ok",`Applied ${a.patchApplyPatchName} → ${t} (${k(e.length)}).`)}catch(e){m("patch-apply-notice","err",`Apply patch failed: ${String(e)}`)}}),j(d("patch-create-orig-drop"),d("patch-create-orig-input"),async e=>{a.patchCreateOrigBytes=await P(e),a.patchCreateOrigName=e.name,d("patch-create-orig-label").textContent=`${e.name} (${k(a.patchCreateOrigBytes.length)})`}),j(d("patch-create-mod-drop"),d("patch-create-mod-input"),async e=>{a.patchCreateModBytes=await P(e),a.patchCreateModName=e.name,d("patch-create-mod-label").textContent=`${e.name} (${k(a.patchCreateModBytes.length)})`}),d("patch-create-btn").addEventListener("click",()=>{if(!a.patchCreateOrigBytes||!a.patchCreateModBytes){m("patch-create-notice","err","Load both Original and Modified ROMs.");return}const e=d("patch-create-format").value;try{const t=Be(a.patchCreateOrigBytes,a.patchCreateModBytes,e),n=`${a.patchCreateOrigName.replace(/\.gba$/i,"")||"patch"}.${e}`;M(t,n),m("patch-create-notice","ok",`Created ${e.toUpperCase()} patch (${t.length} B) → ${n}.`)}catch(t){m("patch-create-notice","err",`Create patch failed: ${String(t)}`)}}),d("mod-export-json-btn").addEventListener("click",()=>{if(!a.romInspection||a.modQueue.length===0)return;const e=oa(He()),t=a.romName.replace(/\.gba$/i,"")||a.romInspection.header.game_code||"project";be(e,`${t}.gbakit-mod.json`,"application/json"),m("mod-studio-notice","ok",`Exported ${a.modQueue.length} mod(s) to ${t}.gbakit-mod.json.`)}),d("mod-import-json-input").addEventListener("change",async e=>{const t=e.target,n=t.files?.[0];if(n)try{const s=await n.text(),i=ra(s,a.romInspection?.sha256);a.modQueue=i.entries,T(),await se(),m("mod-studio-notice","ok",`Imported ${i.entries.length} mod(s) from ${n.name}.`)}catch(s){m("mod-studio-notice","err",`Import rejected: ${String(s)}`)}finally{t.value=""}}),d("mod-clear-btn").addEventListener("click",()=>{a.modQueue=[],T(),se(),m("mod-studio-notice","info","Cleared mod queue.")}),d("mod-build-patch-btn").addEventListener("click",()=>{if(!a.romBytes||a.modQueue.length===0)return;const e=d("mod-build-format").value;try{const t=Ie(),n=Be(a.romBytes,t,e),s=`${a.romName.replace(/\.gba$/i,"")||"mod"}_combined.${e}`;M(n,s),m("mod-studio-notice","ok",`Built combined ${e.toUpperCase()} patch (${n.length} B from ${a.modQueue.length} mod(s)) → ${s}.`)}catch(t){m("mod-studio-notice","err",`Build combined patch failed: ${String(t)}`)}}),d("mod-build-rom-btn").addEventListener("click",()=>{if(!(!a.romBytes||a.modQueue.length===0))try{const e=Ie(),t=`${a.romName.replace(/\.gba$/i,"")||"mod"}_combined.gba`;M(e,t),m("mod-studio-notice","ok",`Built patched ROM (${k(e.length)} from ${a.modQueue.length} mod(s)) → ${t}.`)}catch(e){m("mod-studio-notice","err",`Build patched ROM failed: ${String(e)}`)}}),d("audio-duration-select").addEventListener("change",e=>{a.audioDurationSec=Number(e.target.value)||5}),d("audio-rescan-btn").addEventListener("click",()=>{if(!a.romBytes){m("audio-notice","err","Load a GBA ROM first.");return}$e()}),d("audio-render-btn").addEventListener("click",()=>{fa()}),d("audio-download-wav-btn").addEventListener("click",()=>{if(!a.audioWavBytes||a.selectedAudioTrackIndex===null)return;const e=a.romName.replace(/\.gba$/i,"")||"gba";M(a.audioWavBytes,`${e}_track_${a.selectedAudioTrackIndex}.wav`,"audio/wav")}),d("audio-reset-mixer-btn").addEventListener("click",()=>{a.audioMuteBits=0,a.audioSoloChannel=null,ne()})}async function ha(){da(),va(),await Ct(),a.version=Et(),a.saveDefs=Nt(),d("save-def-count").textContent=a.saveDefs.length.toLocaleString(),W(),R(),D(),ae(),ie(),T(),oe(),q()}ha().catch(e=>{console.error("Gbakit Workbench bootstrap error:",e);const t=document.getElementById("app");t&&(t.innerHTML=`<div class="main-content"><div class="notice notice-err" role="alert">Failed to initialize gbakit-wasm: ${_(String(e))}</div></div>`)});
