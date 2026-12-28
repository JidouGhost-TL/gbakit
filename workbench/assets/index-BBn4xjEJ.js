(function(){const t=document.createElement("link").relList;if(t&&t.supports&&t.supports("modulepreload"))return;for(const i of document.querySelectorAll('link[rel="modulepreload"]'))s(i);new MutationObserver(i=>{for(const o of i)if(o.type==="childList")for(const r of o.addedNodes)r.tagName==="LINK"&&r.rel==="modulepreload"&&s(r)}).observe(document,{childList:!0,subtree:!0});function n(i){const o={};return i.integrity&&(o.integrity=i.integrity),i.referrerPolicy&&(o.referrerPolicy=i.referrerPolicy),i.crossOrigin==="use-credentials"?o.credentials="include":i.crossOrigin==="anonymous"?o.credentials="omit":o.credentials="same-origin",o}function s(i){if(i.ep)return;i.ep=!0;const o=n(i);fetch(i.href,o)}})();function tt(e,t){let n,s,i,o;try{n=S(e,l.__wbindgen_malloc),s=v,i=S(t,l.__wbindgen_malloc),o=v}catch(u){throw i&&l.__wbindgen_free(i,o*1,1),n&&l.__wbindgen_free(n,s*1,1),u}const r=l.apply_patch(n,s,i,o);if(r[3])throw $(r[2]);var d=L(r[0],r[1]).slice();return l.__wbindgen_free(r[0],r[1]*1,1),d}function at(e,t,n){const s=+t,i=+n,o=S(e,l.__wbindgen_malloc),r=v,d=l.classic_nes_unlock(o,r,s,i);if(d[2])throw $(d[1]);return $(d[0])}function st(e,t,n){let s,i,o,r,d,u;try{s=S(e,l.__wbindgen_malloc),i=v,o=S(t,l.__wbindgen_malloc),r=v,d=k(n,l.__wbindgen_malloc,l.__wbindgen_realloc),u=v}catch(b){throw d&&l.__wbindgen_free(d,u*1,1),o&&l.__wbindgen_free(o,r*1,1),s&&l.__wbindgen_free(s,i*1,1),b}const p=l.create_patch(s,i,o,r,d,u);if(p[3])throw $(p[2]);var m=L(p[0],p[1]).slice();return l.__wbindgen_free(p[0],p[1]*1,1),m}function nt(e){let t,n;try{const o=S(e,l.__wbindgen_malloc),r=v,d=l.discover_sound_tracks(o,r);var s=d[0],i=d[1];if(d[3])throw s=0,i=0,$(d[2]);return t=s,n=i,M(s,i)}finally{l.__wbindgen_free(t,n,1)}}function it(e,t,n,s){const i=+t,o=+n,r=0,d=S(e,l.__wbindgen_malloc),u=v,p=l.expand_rom_bytes(d,u,i,o,r);if(p[2])throw $(p[1]);return $(p[0])}function ot(e){let t,n;try{const o=k(e,l.__wbindgen_malloc,l.__wbindgen_realloc),r=v,d=l.export_save_schema(o,r);var s=d[0],i=d[1];if(d[3])throw s=0,i=0,$(d[2]);return t=s,n=i,M(s,i)}finally{l.__wbindgen_free(t,n,1)}}function rt(e,t,n,s,i){let o,r;try{const p=+t,m=+n,b=+s;let _,y,w,h;try{_=S(e,l.__wbindgen_malloc),y=v,w=k(i,l.__wbindgen_malloc,l.__wbindgen_realloc),h=v}catch(B){throw w&&l.__wbindgen_free(w,h*1,1),_&&l.__wbindgen_free(_,y*1,1),B}const x=l.export_table_schema(_,y,p,m,b,w,h);var d=x[0],u=x[1];if(x[3])throw d=0,u=0,$(x[2]);return o=d,r=u,M(d,u)}finally{l.__wbindgen_free(o,r,1)}}function dt(e,t,n,s){const i=+t,o=+n;let r,d,u,p;try{r=S(e,l.__wbindgen_malloc),d=v,u=k(s,l.__wbindgen_malloc,l.__wbindgen_realloc),p=v}catch(_){throw u&&l.__wbindgen_free(u,p*1,1),r&&l.__wbindgen_free(r,d*1,1),_}const m=l.extract_asset_bytes(r,d,i,o,u,p);if(m[3])throw $(m[2]);var b=L(m[0],m[1]).slice();return l.__wbindgen_free(m[0],m[1]*1,1),b}function ct(e,t){let n,s,i,o;try{n=S(e,l.__wbindgen_malloc),s=v,i=k(t,l.__wbindgen_malloc,l.__wbindgen_realloc),o=v}catch(u){throw i&&l.__wbindgen_free(i,o*1,1),n&&l.__wbindgen_free(n,s*1,1),u}const r=l.fix_save_checksums(n,s,i,o);if(r[3])throw $(r[2]);var d=L(r[0],r[1]).slice();return l.__wbindgen_free(r[0],r[1]*1,1),d}function lt(){let e,t;try{const n=l.gbakit_version();return e=n[0],t=n[1],M(n[0],n[1])}finally{l.__wbindgen_free(e,t,1)}}function ut(e){let t,n;try{const o=S(e,l.__wbindgen_malloc),r=v,d=l.generate_asset_map(o,r);var s=d[0],i=d[1];if(d[3])throw s=0,i=0,$(d[2]);return t=s,n=i,M(s,i)}finally{l.__wbindgen_free(t,n,1)}}function pt(e){let t,n;try{const o=k(e,l.__wbindgen_malloc,l.__wbindgen_realloc),r=v,d=l.get_bundled_data_schema(o,r);var s=d[0],i=d[1];if(d[3])throw s=0,i=0,$(d[2]);return t=s,n=i,M(s,i)}finally{l.__wbindgen_free(t,n,1)}}function mt(e){let t,n;try{const o=S(e,l.__wbindgen_malloc),r=v,d=l.inspect_rom(o,r);var s=d[0],i=d[1];if(d[3])throw s=0,i=0,$(d[2]);return t=s,n=i,M(s,i)}finally{l.__wbindgen_free(t,n,1)}}function bt(e,t){let n,s;try{let r,d,u,p;try{r=S(e,l.__wbindgen_malloc),d=v,u=k(t,l.__wbindgen_malloc,l.__wbindgen_realloc),p=v}catch(b){throw u&&l.__wbindgen_free(u,p*1,1),r&&l.__wbindgen_free(r,d*1,1),b}const m=l.inspect_save(r,d,u,p);var i=m[0],o=m[1];if(m[3])throw i=0,o=0,$(m[2]);return n=i,s=o,M(i,o)}finally{l.__wbindgen_free(n,s,1)}}function ft(e,t,n,s){let i,o;try{const u=+t,p=+n;let m,b,_,y;try{m=S(e,l.__wbindgen_malloc),b=v,_=k(s,l.__wbindgen_malloc,l.__wbindgen_realloc),y=v}catch(h){throw _&&l.__wbindgen_free(_,y*1,1),m&&l.__wbindgen_free(m,b*1,1),h}const w=l.inspect_studio_asset(m,b,u,p,_,y);var r=w[0],d=w[1];if(w[3])throw r=0,d=0,$(w[2]);return i=r,o=d,M(r,d)}finally{l.__wbindgen_free(i,o,1)}}function ht(){let e,t;try{const n=l.list_bundled_data_schemas();return e=n[0],t=n[1],M(n[0],n[1])}finally{l.__wbindgen_free(e,t,1)}}function vt(){let e,t;try{const n=l.list_save_definitions();return e=n[0],t=n[1],M(n[0],n[1])}finally{l.__wbindgen_free(e,t,1)}}function gt(e,t,n){const s=+t,i=+n,o=S(e,l.__wbindgen_malloc),r=v,d=l.normalize_jpeg_jfif(o,r,s,i);if(d[3])throw $(d[2]);var u=L(d[0],d[1]).slice();return l.__wbindgen_free(d[0],d[1]*1,1),u}function _t(e,t,n){let s,i,o,r,d,u;try{s=S(e,l.__wbindgen_malloc),i=v,o=k(t,l.__wbindgen_malloc,l.__wbindgen_realloc),r=v,d=k(n,l.__wbindgen_malloc,l.__wbindgen_realloc),u=v}catch(b){throw d&&l.__wbindgen_free(d,u*1,1),o&&l.__wbindgen_free(o,r*1,1),s&&l.__wbindgen_free(s,i*1,1),b}const p=l.patch_save(s,i,o,r,d,u);if(p[3])throw $(p[2]);var m=L(p[0],p[1]).slice();return l.__wbindgen_free(p[0],p[1]*1,1),m}function yt(e,t,n,s,i,o,r){const d=+t,u=+n,p=+o,m=+r;let b,_,y,w,h,x;try{b=S(e,l.__wbindgen_malloc),_=v,y=k(s,l.__wbindgen_malloc,l.__wbindgen_realloc),w=v,h=S(i,l.__wbindgen_malloc),x=v}catch(T){throw h&&l.__wbindgen_free(h,x*1,1),y&&l.__wbindgen_free(y,w*1,1),b&&l.__wbindgen_free(b,_*1,1),T}const B=l.preview_asset_rgba(b,_,d,u,y,w,h,x,p,m);if(B[2])throw $(B[1]);return $(B[0])}function wt(e,t,n,s,i){const o=+t,r=+n,d=+i;let u,p,m,b;try{u=S(e,l.__wbindgen_malloc),p=v,m=k(s,l.__wbindgen_malloc,l.__wbindgen_realloc),b=v}catch(y){throw m&&l.__wbindgen_free(m,b*1,1),u&&l.__wbindgen_free(u,p*1,1),y}const _=l.preview_audio_asset_wav(u,p,o,r,m,b,d);if(_[2])throw $(_[1]);return $(_[0])}function xt(e,t,n,s){const i=+t,o=+n;let r,d,u,p;try{r=S(e,l.__wbindgen_malloc),d=v,u=k(s,l.__wbindgen_malloc,l.__wbindgen_realloc),p=v}catch(b){throw u&&l.__wbindgen_free(u,p*1,1),r&&l.__wbindgen_free(r,d*1,1),b}const m=l.preview_palette_rgba(r,d,i,o,u,p);if(m[2])throw $(m[1]);return $(m[0])}function $t(e,t,n,s){let i,o;try{const u=+t,p=+n;let m,b,_,y;try{m=S(e,l.__wbindgen_malloc),b=v,_=k(s,l.__wbindgen_malloc,l.__wbindgen_realloc),y=v}catch(h){throw _&&l.__wbindgen_free(_,y*1,1),m&&l.__wbindgen_free(m,b*1,1),h}const w=l.preview_schema_asset(m,b,u,p,_,y);var r=w[0],d=w[1];if(w[3])throw r=0,d=0,$(w[2]);return i=r,o=d,M(r,d)}finally{l.__wbindgen_free(i,o,1)}}function St(){return l.registered_format_count()>>>0}function kt(e,t,n,s){const i=+t,o=+n,r=+s,d=S(e,l.__wbindgen_malloc),u=v,p=l.render_sound_track_wav(d,u,i,o,r);if(p[3])throw $(p[2]);var m=L(p[0],p[1]).slice();return l.__wbindgen_free(p[0],p[1]*1,1),m}function Bt(e,t,n,s,i,o,r,d,u,p,m){const b=+t,_=+n,y=+i,w=+o,h=+u,x=+p,B=+m;let T,ue,K,pe,X,me,Z,be;try{T=S(e,l.__wbindgen_malloc),ue=v,K=k(s,l.__wbindgen_malloc,l.__wbindgen_realloc),pe=v,X=k(r,l.__wbindgen_malloc,l.__wbindgen_realloc),me=v,Z=S(d,l.__wbindgen_malloc),be=v}catch(et){throw Z&&l.__wbindgen_free(Z,be*1,1),X&&l.__wbindgen_free(X,me*1,1),K&&l.__wbindgen_free(K,pe*1,1),T&&l.__wbindgen_free(T,ue*1,1),et}const fe=l.render_tilemap_composite(T,ue,b,_,K,pe,y,w,X,me,Z,be,h,x,B);if(fe[2])throw $(fe[1]);return $(fe[0])}function At(e,t,n,s,i,o){const r=+t,d=+n,u=+i;let p,m,b,_,y,w;try{p=S(e,l.__wbindgen_malloc),m=v,b=S(s,l.__wbindgen_malloc),_=v,y=k(o,l.__wbindgen_malloc,l.__wbindgen_realloc),w=v}catch(x){throw y&&l.__wbindgen_free(y,w*1,1),b&&l.__wbindgen_free(b,_*1,1),p&&l.__wbindgen_free(p,m*1,1),x}const h=l.replace_asset_and_diff(p,m,r,d,b,_,u,y,w);if(h[2])throw $(h[1]);return $(h[0])}function Ct(e,t,n,s,i){const o=+t,r=+n,d=+i;let u,p,m,b;try{u=S(e,l.__wbindgen_malloc),p=v,m=S(s,l.__wbindgen_malloc),b=v}catch(y){throw m&&l.__wbindgen_free(m,b*1,1),u&&l.__wbindgen_free(u,p*1,1),y}const _=l.replace_asset_bytes(u,p,o,r,m,b,d);if(_[2])throw $(_[1]);return $(_[0])}function Mt(e,t,n,s,i){const o=+t,r=+n;let d,u,p,m,b,_;try{d=S(e,l.__wbindgen_malloc),u=v,p=k(s,l.__wbindgen_malloc,l.__wbindgen_realloc),m=v,b=k(i,l.__wbindgen_malloc,l.__wbindgen_realloc),_=v}catch(h){throw b&&l.__wbindgen_free(b,_*1,1),p&&l.__wbindgen_free(p,m*1,1),d&&l.__wbindgen_free(d,u*1,1),h}const y=l.replace_schema_asset(d,u,o,r,p,m,b,_);if(y[3])throw $(y[2]);var w=L(y[0],y[1]).slice();return l.__wbindgen_free(y[0],y[1]*1,1),w}function It(e,t,n,s){let i,o;try{const u=+n,p=+s;let m,b,_,y;try{m=S(e,l.__wbindgen_malloc),b=v,_=k(t,l.__wbindgen_malloc,l.__wbindgen_realloc),y=v}catch(h){throw _&&l.__wbindgen_free(_,y*1,1),m&&l.__wbindgen_free(m,b*1,1),h}const w=l.scan_tables(m,b,_,y,u,p);var r=w[0],d=w[1];if(w[3])throw r=0,d=0,$(w[2]);return i=r,o=d,M(r,d)}finally{l.__wbindgen_free(i,o,1)}}function Et(e,t){let n,s;try{let r,d,u,p;try{r=S(e,l.__wbindgen_malloc),d=v,u=k(t,l.__wbindgen_malloc,l.__wbindgen_realloc),p=v}catch(b){throw u&&l.__wbindgen_free(u,p*1,1),r&&l.__wbindgen_free(r,d*1,1),b}const m=l.schema_decode_csv(r,d,u,p);var i=m[0],o=m[1];if(m[3])throw i=0,o=0,$(m[2]);return n=i,s=o,M(i,o)}finally{l.__wbindgen_free(n,s,1)}}function Lt(e,t,n){let s,i,o,r,d,u;try{s=S(e,l.__wbindgen_malloc),i=v,o=k(t,l.__wbindgen_malloc,l.__wbindgen_realloc),r=v,d=k(n,l.__wbindgen_malloc,l.__wbindgen_realloc),u=v}catch(b){throw d&&l.__wbindgen_free(d,u*1,1),o&&l.__wbindgen_free(o,r*1,1),s&&l.__wbindgen_free(s,i*1,1),b}const p=l.schema_patch_csv(s,i,o,r,d,u);if(p[3])throw $(p[2]);var m=L(p[0],p[1]).slice();return l.__wbindgen_free(p[0],p[1]*1,1),m}function Ot(){return{__proto__:null,"./gbakit_wasm_bg.js":{__proto__:null,__wbg___wbindgen_throw_4c88d8bf264fd984:function(t,n){throw new Error(M(t,n))},__wbg_new_cd4348290afae586:function(){return new Object},__wbg_new_from_slice_b8daf545a41c6aa0:function(t,n){return new Uint8Array(L(t,n))},__wbg_set_2793479888329cb6:function(){return Nt(function(t,n,s){return Reflect.set(t,n,s)},arguments)},__wbindgen_generic_0000000000000001:function(t){return t},__wbindgen_generic_0000000000000002:function(t,n){return M(t,n)},__wbindgen_init_externref_table:function(){const t=l.__wbindgen_externrefs;t.set(0,void 0),t.set(1024,void 0),t.set(1025,null),t.set(1026,!0),t.set(1027,!1)}}}}function Tt(e){const t=l.__externref_table_alloc();return l.__wbindgen_externrefs.set(t,e),t}function L(e,t){return e=e>>>0,F().subarray(e/1,e/1+t)}function M(e,t){return e=e>>>0,Rt(F().subarray(e,e+t))}let H=null;function F(){return(H===null||H.byteLength===0)&&(H=new Uint8Array(l.memory.buffer)),H}function Nt(e,t){try{return e.apply(this,t)}catch(n){const s=Tt(n);l.__wbindgen_exn_store(s)}}function S(e,t){const n=t(e.length*1,1)>>>0;return F().set(e,n/1),v=e.length,n}function k(e,t,n){if(n===void 0){const d=W.encode(e),u=t(d.length,1)>>>0;return F().subarray(u,u+d.length).set(d),v=d.length,u}let s=e.length,i=t(s,1)>>>0;const o=F();let r=0;for(;r<s;r++){const d=e.charCodeAt(r);if(d>127)break;o[i+r]=d}if(r!==s){r!==0&&(e=e.slice(r)),i=n(i,s,s=r+e.length*3,1)>>>0;const d=F().subarray(i+r,i+s),u=W.encodeInto(e,d);r+=u.written,i=n(i,s,r,1)>>>0}return v=r,i}function $(e){const t=l.__wbindgen_externrefs.get(e);return l.__externref_table_dealloc(e),t}let Y=new TextDecoder("utf-8",{ignoreBOM:!0});Y.decode();const Pt=2146435072;let he=0;function Rt(e){return he+=e.length,he>=Pt&&(Y=new TextDecoder("utf-8",{ignoreBOM:!0}),Y.decode(),he=e.length),Y.decode(e)}const W=new TextEncoder;"encodeInto"in W||(W.encodeInto=function(e,t){const n=W.encode(e);return t.set(n),{read:e.length,written:n.length}});let v=0,l;function jt(e,t){return l=e.exports,H=null,l.__wbindgen_start(),l}async function Dt(e,t){if(typeof Response=="function"&&e instanceof Response){if(!e.ok)throw new Error(`failed to fetch Wasm: ${e.status} ${e.statusText} fetching '${e.url}'`);if(typeof WebAssembly.instantiateStreaming=="function")try{return await WebAssembly.instantiateStreaming(e,t)}catch(i){if(n(e.type)&&e.headers.get("Content-Type")!=="application/wasm")console.warn("`WebAssembly.instantiateStreaming` failed because your server does not serve Wasm with `application/wasm` MIME type. Falling back to `WebAssembly.instantiate` which is slower. Original error:\n",i);else throw i}const s=await e.arrayBuffer();return await WebAssembly.instantiate(s,t)}else{const s=await WebAssembly.instantiate(e,t);return s instanceof WebAssembly.Instance?{instance:s,module:e}:s}function n(s){switch(s){case"basic":case"cors":case"default":return!0}return!1}}let J;async function Ut(e){return l!==void 0?l:(J===void 0&&(J=zt(e),J.catch(()=>{J=void 0})),J)}async function zt(e){e!==void 0&&(Object.getPrototypeOf(e)===Object.prototype?{module_or_path:e}=e:console.warn("using deprecated parameters for the initialization function; pass a single object instead")),e===void 0&&(e=new URL(""+new URL("gbakit_wasm_bg-BIPjgB1X.wasm",import.meta.url).href,import.meta.url));const t=Ot();(typeof e=="string"||typeof Request=="function"&&e instanceof Request||typeof URL=="function"&&e instanceof URL)&&(e=fetch(e));const{instance:n,module:s}=await Dt(await e,t);return jt(n)}const Ft=""+new URL("gbakit_wasm_bg-BIPjgB1X.wasm",import.meta.url).href;let ve=null;function Jt(){return ve||(ve=Ut({module_or_path:Ft}).then(()=>{})),ve}function Ht(){return lt()}function Gt(){return St()}function Wt(e,t,n,s,i=0){const o=wt(e,t,n,s,i);return{wav:o.wav instanceof Uint8Array?o.wav:new Uint8Array(o.wav),sample_rate:o.sample_rate,channels:o.channels,sample_count:o.sample_count,duration_ms:o.duration_ms,encoding:o.encoding}}function qt(e,t,n,s){return JSON.parse(ft(e,t,n,s))}function Vt(e,t,n){return gt(e,t,n)}function Qt(){return JSON.parse(ht())}function Kt(e){return pt(e)}function Xt(e){return JSON.parse(mt(e))}function Zt(e){return JSON.parse(ut(e))}function ge(e,t,n,s,i,o,r){const d=yt(e,t,n,s,i,o,r);return{width:d.width,height:d.height,rgba:d.rgba instanceof Uint8Array?d.rgba:new Uint8Array(d.rgba)}}function Yt(e,t,n,s){const i=xt(e,t,n,s);return{count:i.count,sub_palettes:i.sub_palettes,width:i.width,height:i.height,rgba:i.rgba instanceof Uint8Array?i.rgba:new Uint8Array(i.rgba)}}function Ae(e,t,n,s){return dt(e,t,n,s)}function Ue(e,t,n,s,i){const o=Ct(e,t,n,s,i);return{rom:o.rom instanceof Uint8Array?o.rom:new Uint8Array(o.rom),relocated:!!o.relocated,new_offset:o.new_offset,patched_pointers:o.patched_pointers}}function ea(){return JSON.parse(vt())}function ze(e,t){return JSON.parse(bt(e,t))}function ta(e,t,n){return _t(e,t,JSON.stringify(n))}function aa(e,t){return ct(e,t)}function sa(e){return ot(e)}function na(e,t,n,s){const i=it(e,t,n);return{rom:i.rom instanceof Uint8Array?i.rom:new Uint8Array(i.rom),report:JSON.parse(i.report_json)}}function ia(e,t,n){const s=at(e,t,n);return{bytes:s.bytes instanceof Uint8Array?s.bytes:new Uint8Array(s.bytes),report:JSON.parse(s.report_json)}}function Le(e,t,n){return st(e,t,n)}function oa(e,t){return tt(e,t)}function ra(e,t,n,s){return JSON.parse(It(e,t,n,s))}function da(e,t,n,s,i){return rt(e,t,n,s,i)}function ca(e,t){return Et(e,t)}function la(e,t,n){return Lt(e,t,n)}function ua(e,t,n,s){return JSON.parse($t(e,t,n,s))}function xe(e,t,n,s,i){return Mt(e,t,n,s,i)}function pa(e,t,n,s,i,o,r,d,u,p,m){const b=Bt(e,t,n,s,i,o,r,d,u,p,m);return{width:b.width,height:b.height,rgba:b.rgba instanceof Uint8Array?b.rgba:new Uint8Array(b.rgba)}}function ma(e){return JSON.parse(nt(e))}function ba(e,t,n,s){return kt(e,t,n,s)}function fa(e,t,n,s,i,o){const r=At(e,t,n,s,i,o);return{rom:r.rom instanceof Uint8Array?r.rom:new Uint8Array(r.rom),patch:r.patch instanceof Uint8Array?r.patch:new Uint8Array(r.patch),relocated:!!r.relocated,new_offset:r.new_offset,patched_pointers:r.patched_pointers}}const Oe=[{id:"all",label:"All"},{id:"images",label:"Images / Tiles"},{id:"tilemaps",label:"Tilemaps"},{id:"palettes",label:"Palettes"},{id:"audio",label:"Audio"},{id:"text",label:"Text"},{id:"tables",label:"Tables"},{id:"schema",label:"Schema"},{id:"other",label:"Other"}];function Fe(e){const t=e.mapping?.params?.codec;if(typeof t=="string"&&t.trim().length>0)return t.trim();const n=(e.format_id??"").trim();return n.startsWith("compress.")?n:e.mapping?.kind==="compressed"?n||"compress.unknown":null}function O(e){const t=(e.mapping?.inner_format??"").trim();if(t)return t;const n=e.mapping?.params?.inner_format;if(typeof n=="string"&&n.trim().length>0)return n.trim();const s=(e.format_id??"").trim();return s&&!s.startsWith("compress.")?s:""}function U(e){const t=O(e).toLowerCase(),n=(e.format_id??"").toLowerCase(),s=`${t} ${n}`,i=e.mapping?.kind,o=e.mapping?.opaque_class;return i==="schema"||t==="gba.data.schema"||t==="data-schema"||n==="gba.data.schema"||e.mapping?.schema_ref||e.mapping?.params?.schema||e.mapping?.params?.schema_ref?"schema":t.includes("palette")||t.includes("bgr555")||n.includes("palette")||n.includes("bgr555")||e.id.startsWith("pal")?"palettes":t.includes("tilemap")||t.includes("screenblock")||n.includes("tilemap")||n.includes("screenblock")?"tilemaps":i==="raw-image"||t.startsWith("gfx.")||t.includes("4bpp")||t.includes("8bpp")||t.includes("tile")||t.includes("bitmap")||t.includes("sprite")||t.includes("dimps-bg")||n.startsWith("gfx.")||n.includes("4bpp")||n.includes("8bpp")||n.includes("dimps-bg")?"images":i==="raw-audio"||s.includes("audio.")||s.includes("m4a")||s.includes("sound")||s.includes("song")||s.includes("pcm")||s.includes("gax")||s.includes("musyx")?"audio":s.includes("text.")||s.includes("string")||s.includes("font")||o==="script"?"text":s.includes("table.")||s.includes("gba.data.schema")||s.includes("pointer")||s.includes("record")||o==="table"?"tables":"other"}function Je(e){return U(e)==="palettes"}function q(e){const t=Fe(e),n=O(e).toLowerCase(),i=(typeof e.mapping?.params?.bpp=="number"?e.mapping.params.bpp:null)===8||n.includes("8bpp")||(e.format_id??"").includes("8bpp");return t?i?`${t}-8bpp`:`${t}-4bpp`:n||(e.format_id??(i?"8bpp":"4bpp"))}function ha(e){const t=e.mapping?.relations?.palette;if(typeof t=="string"&&t.length>0)return t;if(Array.isArray(t)&&t.length>0)return t[0];const n=e.mapping?.paired_with;return typeof n=="string"&&n.length>0?n:Array.isArray(n)&&n.length>0?n[0]:null}function va(e){const t=e.mapping?.params?.width;return typeof t=="number"&&Number.isFinite(t)&&t>0?Math.round(t):null}function ga(e){const t=e.mapping?.params?.palette_index;return typeof t=="number"&&Number.isFinite(t)&&t>=0?Math.floor(t):0}const _a=new Set(["studio.magicpockets-vfs","studio.brownie-offset-bank","studio.torus-southpaw-tex-bank","studio.vv-sprite-bank","studio.mobius-lz-tileset","studio.torus-dpak","studio.halfbrick-hbpak","studio.visual-impact-vfs","studio.independent-arts-daup","studio.capcom-mmbn-sprite","studio.digitaleclipse-sprite-bank","studio.dimps-stage-map","studio.dimps-bg","audio.fullfat-sample-bank","gfx.jpeg-jfif","rom.pointer-table","text.ascii-table","text.sjis-table"]),ya=new Set(["studio.mobius-lz-tileset","studio.torus-southpaw-tex-bank","studio.vv-sprite-bank","studio.capcom-mmbn-sprite","studio.digitaleclipse-sprite-bank","studio.dimps-bg","studio.dimps-stage-map","gfx.jpeg-jfif"]);function wa(e){return e?U(e)==="audio":!1}function Te(e){if(!e)return!1;const t=O(e).toLowerCase()||(e.format_id??"").toLowerCase();return _a.has(t)}function xa(e){if(!e)return!1;const t=O(e).toLowerCase()||(e.format_id??"").toLowerCase();return ya.has(t)}function I(e,t,n="application/octet-stream"){const s=new Uint8Array(e.byteLength);s.set(e);const i=new Blob([s],{type:n}),o=URL.createObjectURL(i),r=document.createElement("a");r.href=o,r.download=t,document.body.appendChild(r),r.click(),r.remove(),setTimeout(()=>URL.revokeObjectURL(o),1e3)}function _e(e,t,n="text/plain;charset=utf-8"){const s=new Blob([e],{type:n}),i=URL.createObjectURL(s),o=document.createElement("a");o.href=i,o.download=t,document.body.appendChild(o),o.click(),o.remove(),setTimeout(()=>URL.revokeObjectURL(i),1e3)}function C(e,t=8){return`0x${(e>>>0).toString(16).toUpperCase().padStart(t,"0")}`}function A(e){return e<1024?`${e} B`:e<1024*1024?`${(e/1024).toFixed(1)} KiB`:`${(e/(1024*1024)).toFixed(2)} MiB`}function g(e){return e.replace(/&/g,"&amp;").replace(/</g,"&lt;").replace(/>/g,"&gt;").replace(/"/g,"&quot;").replace(/'/g,"&#39;")}function R(e){return e.arrayBuffer().then(t=>new Uint8Array(t))}const $a="gbakit-workbench-mods",Sa=1,N="projects";function Ce(){return new Promise((e,t)=>{if(typeof indexedDB>"u"){t(new Error("IndexedDB is unavailable in this browser context"));return}const n=indexedDB.open($a,Sa);n.onupgradeneeded=()=>{const s=n.result;s.objectStoreNames.contains(N)||s.createObjectStore(N,{keyPath:"romSha256"})},n.onsuccess=()=>e(n.result),n.onerror=()=>t(n.error??new Error("Failed to open IndexedDB"))})}async function ka(e){if(!e.romSha256)return;const t=await Ce();try{await new Promise((n,s)=>{const i=t.transaction(N,"readwrite");i.objectStore(N).put(e),i.oncomplete=()=>n(),i.onerror=()=>s(i.error??new Error("IndexedDB transaction failed")),i.onabort=()=>s(i.error??new Error("IndexedDB transaction aborted"))})}finally{t.close()}}async function Ba(e){if(!e)return null;const t=await Ce();try{return await new Promise((n,s)=>{const r=t.transaction(N,"readonly").objectStore(N).get(e);r.onsuccess=()=>n(r.result??null),r.onerror=()=>s(r.error??new Error("Failed to read mod project"))})}finally{t.close()}}async function Aa(e){if(!e)return;const t=await Ce();try{await new Promise((n,s)=>{const i=t.transaction(N,"readwrite");i.objectStore(N).delete(e),i.oncomplete=()=>n(),i.onerror=()=>s(i.error??new Error("Failed to delete mod project"))})}finally{t.close()}}function Ca(e){let n="";for(let s=0;s<e.length;s+=32768){const i=e.subarray(s,Math.min(s+32768,e.length));n+=String.fromCharCode(...i)}return btoa(n)}function Ma(e){const t=atob(e),n=new Uint8Array(t.length);for(let s=0;s<t.length;s++)n[s]=t.charCodeAt(s);return n}function Ia(e){return JSON.stringify(e,null,2)}function Ea(e,t){let n;try{n=JSON.parse(e)}catch(d){throw new Error(`Invalid .gbakit-mod.json syntax: ${String(d)}`)}if(!n||typeof n!="object"||Array.isArray(n))throw new Error("Invalid .gbakit-mod.json: root must be a JSON object");const s=n;if(s.schema!=="gbakit.mod-project/1")throw new Error(`Unsupported mod project schema ${JSON.stringify(s.schema)}; expected "gbakit.mod-project/1"`);const i=typeof s.romSha256=="string"?s.romSha256.trim().toLowerCase():"";if(!i)throw new Error("Invalid .gbakit-mod.json: missing romSha256");if(t&&t.trim().toLowerCase()!==i)throw new Error(`ROM SHA-256 mismatch: mod project targets ${i.slice(0,16)}... but loaded ROM is ${t.slice(0,16)}...`);if(!Array.isArray(s.entries))throw new Error("Invalid .gbakit-mod.json: entries must be an array");const o=new Set,r=[];for(let d=0;d<s.entries.length;d++){const u=s.entries[d];if(!u||typeof u!="object")throw new Error(`Invalid .gbakit-mod.json: entry #${d} must be an object`);const p=typeof u.id=="string"?u.id.trim():"";if(!p)throw new Error(`Invalid .gbakit-mod.json: entry #${d} missing non-empty id`);if(o.has(p))throw new Error(`Duplicate entry ID "${p}" in .gbakit-mod.json`);o.add(p);const m=u.kind;if(m!=="asset-bytes"&&m!=="schema-json")throw new Error(`Invalid mod entry "${p}": unsupported kind ${JSON.stringify(m)}`);const b=Number(u.offset),_=Number(u.capacity);if(!Number.isInteger(b)||b<0)throw new Error(`Invalid mod entry "${p}": offset must be a non-negative integer`);if(!Number.isInteger(_)||_<=0)throw new Error(`Invalid mod entry "${p}": capacity must be a positive integer`);if(m==="asset-bytes"&&typeof u.bytesBase64!="string")throw new Error(`Invalid mod entry "${p}": asset-bytes requires bytesBase64`);if(m==="schema-json"&&(typeof u.schemaJson!="string"||typeof u.editsJson!="string"))throw new Error(`Invalid mod entry "${p}": schema-json requires schemaJson and editsJson`);r.push({id:p,kind:m,label:typeof u.label=="string"&&u.label?u.label:p,offset:b,capacity:_,allowRelocate:!!u.allowRelocate,bytesBase64:typeof u.bytesBase64=="string"?u.bytesBase64:void 0,schemaJson:typeof u.schemaJson=="string"?u.schemaJson:void 0,editsJson:typeof u.editsJson=="string"?u.editsJson:void 0,createdAt:typeof u.createdAt=="string"?u.createdAt:new Date().toISOString()})}return{schema:"gbakit.mod-project/1",romSha256:i,romTitle:typeof s.romTitle=="string"?s.romTitle:"",romGameCode:typeof s.romGameCode=="string"?s.romGameCode:"",entries:r,updatedAt:typeof s.updatedAt=="string"?s.updatedAt:new Date().toISOString()}}const a={version:"loading...",formatCount:0,activeTab:"inspector",romBytes:null,romName:"",romInspection:null,assetMap:null,assetDomain:"all",assetSearch:"",selectedAssetId:null,selectedPaletteId:"",subPaletteIndex:0,subPaletteCount:1,tilesPerRow:0,zoom:2,replaceFileBytes:null,replaceFileName:"",assetAudioWavBytes:null,assetAudioBlobUrl:null,selectedTilesetId:"",tilemapWidthTiles:32,tilemapIs8bpp:!1,hexOffset:0,saveDefs:[],selectedSaveGameCode:"",saveSearch:"",savBytes:null,savName:"",savInspection:null,savPendingEdits:new Map,bundledDataSchemas:[],tableScan:null,selectedTable:null,activeSchemaJson:"",activeCsvText:"",patchApplyOrigBytes:null,patchApplyOrigName:"",patchApplyPatchBytes:null,patchApplyPatchName:"",patchCreateOrigBytes:null,patchCreateOrigName:"",patchCreateModBytes:null,patchCreateModName:"",modQueue:[],audioDiscoveredForSha256:null,audioDiscovery:null,selectedAudioTrackIndex:null,audioMuteBits:0,audioSoloChannel:null,audioDurationSec:5,audioWavBytes:null,audioBlobUrl:null},Ne=400,$e=256;function c(e){const t=document.getElementById(e);if(!t)throw new Error(`Missing element #${e}`);return t}function f(e,t,n=""){const s=c(e);if(t==="clear"||!n){s.innerHTML="";return}const i=t==="err"?' role="alert"':' role="status"';s.innerHTML=`<div class="notice notice-${t}"${i}>${g(n)}</div>`}function z(e,t,n){e.addEventListener("click",()=>t.click()),e.addEventListener("dragover",s=>{s.preventDefault(),e.classList.add("dragover")}),e.addEventListener("dragleave",()=>e.classList.remove("dragover")),e.addEventListener("drop",s=>{s.preventDefault(),e.classList.remove("dragover");const i=s.dataTransfer?.files?.[0];i&&n(i)}),t.addEventListener("change",()=>{const s=t.files?.[0];s&&(n(s),t.value="")})}function se(e,t=a.assetMap){if(!e)return;const n=e.mapping?.schema_ref;if(n){const s=t?.shared?.schemas?.[n];if(s!==void 0)return s}return e.mapping?.params?.schema}function Se(e){if(!e)return!1;const t=(e.format_id??"").toLowerCase(),n=O(e).toLowerCase();return(e.mapping?.kind==="schema"||t==="gba.data.schema"||n==="gba.data.schema")&&se(e)!==void 0}function La(){const e=c("app");e.innerHTML=`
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
                <div style="display:flex;gap:6px;align-items:center;">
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
                    <option value="custom">Custom</option>
                  </select>
                  <input
                    id="tiles-per-row-custom"
                    type="number"
                    min="1"
                    max="256"
                    step="1"
                    placeholder="1..256"
                    title="Custom tiles per row (1..256)"
                    style="width:78px;"
                    data-testid="tiles-per-row-custom"
                  />
                </div>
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

            <!-- Inline Audio Preview Panel (visible when an audio entry is selected) -->
            <div id="asset-audio-panel" style="display:none;margin-top:12px;padding:10px;border:1px solid var(--border-subtle);border-radius:6px;background:var(--bg);" data-testid="asset-audio-panel">
              <div class="card-header" style="margin-bottom:8px;">
                <h4 class="card-title" style="font-size:13px;">Inline Audio Preview</h4>
                <span id="asset-audio-meta" class="muted mono" data-testid="asset-audio-meta"></span>
              </div>
              <div class="form-row" style="align-items:center;margin-bottom:8px;">
                <audio id="asset-audio-player" controls style="flex:1;min-width:220px;height:34px;" data-testid="asset-audio-player"></audio>
                <button id="asset-audio-play-btn" class="btn btn-sm btn-primary" data-testid="asset-audio-play-btn">Play</button>
                <button id="asset-audio-stop-btn" class="btn btn-sm" data-testid="asset-audio-stop-btn">Stop</button>
                <button id="asset-audio-download-btn" class="btn btn-sm btn-success" disabled data-testid="asset-audio-download-btn">Download .wav</button>
              </div>
              <div id="asset-audio-notice" data-testid="asset-audio-notice"></div>
            </div>

            <!-- Inline Studio Archive / Pointer Table / Text Table Inspector -->
            <div id="asset-archive-panel" style="display:none;margin-top:12px;padding:10px;border:1px solid var(--border-subtle);border-radius:6px;background:var(--bg);" data-testid="asset-archive-panel">
              <div class="card-header" style="margin-bottom:8px;">
                <h4 class="card-title" style="font-size:13px;">Archive / Table Inspector</h4>
                <span id="asset-archive-summary" class="muted mono" data-testid="asset-archive-summary"></span>
              </div>
              <div id="asset-archive-badges" class="form-row" style="margin-bottom:8px;gap:6px;"></div>
              <div class="table-wrap" style="max-height:240px;">
                <table data-testid="asset-archive-table">
                  <thead id="asset-archive-thead"></thead>
                  <tbody id="asset-archive-tbody"></tbody>
                </table>
              </div>
              <div id="asset-archive-notice" data-testid="asset-archive-notice"></div>
            </div>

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
            <div class="form-row" style="margin-bottom:10px;align-items:flex-end;" data-testid="bundled-schema-bar">
              <div class="form-field" style="flex:1;">
                <label for="bundled-schema-select">Bundled Flagship Schemas</label>
                <select id="bundled-schema-select" data-testid="bundled-schema-select"></select>
              </div>
              <button id="bundled-schema-load-btn" class="btn btn-sm btn-primary" data-testid="bundled-schema-load-btn">Load</button>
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
  `}function V(){const e=a.formatCount>0?` • ${a.formatCount} formats`:"";if(c("status-version").textContent=`gbakit v${a.version}${e}`,c("clear-rom-btn").disabled=!a.romBytes,a.romBytes&&a.romInspection){const t=a.romInspection.header;c("status-rom").textContent=`ROM: ${a.romName} [${t.game_code}] (${A(a.romBytes.length)})`}else c("status-rom").textContent="ROM: none";a.savBytes?c("status-sav").textContent=`SAV: ${a.savName} (${A(a.savBytes.length)})`:c("status-sav").textContent="SAV: none"}function He(e){a.activeTab=e,document.querySelectorAll(".nav-tab").forEach(t=>{t.classList.toggle("active",t.dataset.tab===e)}),document.querySelectorAll(".tab-panel").forEach(t=>{t.classList.toggle("active",t.id===`panel-${e}`)}),e==="audio"&&a.romBytes&&a.romInspection&&a.audioDiscoveredForSha256!==a.romInspection.sha256&&Ee()}function D(){const e=c("hex-inspector-view"),t=c("hex-jump-input");if(!a.romBytes||a.romBytes.length===0){e.textContent="Load a ROM to inspect bytes at any offset.",t.value="";return}const n=Math.max(0,a.romBytes.length-1),s=Math.max(0,Math.min(a.hexOffset,n))&-16;a.hexOffset=s,t.value=C(s,6);const i=Math.min(a.romBytes.length,s+$e),o=[];for(let r=s;r<i;r+=16){const d=[];let u="";for(let p=0;p<16;p++){if(r+p<i){const m=a.romBytes[r+p];d.push(m.toString(16).toUpperCase().padStart(2,"0")),u+=m>=32&&m<=126?String.fromCharCode(m):"."}else d.push("  "),u+=" ";p===7&&d.push("")}o.push(`${C(r,8)}  ${d.join(" ")}  |${u}|`)}e.textContent=o.join(`
`)}function Me(e){if(!a.romBytes)return;let t=e>>>0;t>=134217728&&t<167772160&&(t=t-134217728),a.hexOffset=Math.max(0,Math.min(t,Math.max(0,a.romBytes.length-1))),He("assets"),D(),c("hex-inspector-card").scrollIntoView({behavior:"smooth",block:"nearest"})}function Ge(){a.audioDiscoveredForSha256=null,a.audioDiscovery=null,a.selectedAudioTrackIndex=null,a.audioMuteBits=0,a.audioSoloChannel=null,a.audioWavBytes=null,a.audioBlobUrl&&(URL.revokeObjectURL(a.audioBlobUrl),a.audioBlobUrl=null);const e=c("audio-bgm-player");e.pause(),e.removeAttribute("src"),e.load(),f("audio-notice","clear"),ne(),le()}function ne(){a.assetAudioWavBytes=null,a.assetAudioBlobUrl&&(URL.revokeObjectURL(a.assetAudioBlobUrl),a.assetAudioBlobUrl=null);const e=document.getElementById("asset-audio-player");e&&(e.pause(),e.removeAttribute("src"),e.load());const t=document.getElementById("asset-audio-download-btn");t&&(t.disabled=!0);const n=document.getElementById("asset-audio-meta");n&&(n.textContent=""),f("asset-audio-notice","clear")}let ye=null;function Oa(e,t){if(!e)return t;try{ye||(ye=new TextDecoder("shift-jis",{fatal:!1}));const n=e.length/2,s=new Uint8Array(n);for(let i=0;i<n;i++)s[i]=parseInt(e.slice(i*2,i*2+2),16);return ye.decode(s)}catch{return t}}function Ie(){const e=c("bundled-schema-select"),t=c("bundled-schema-load-btn");if(!a.bundledDataSchemas.length){e.innerHTML='<option value="">(No bundled schemas)</option>',t.disabled=!0;return}const n=a.romInspection?.header.game_code?.trim().toUpperCase()??"",s=e.value,i=n?a.bundledDataSchemas.filter(d=>d.game_code.toUpperCase()===n):[],o=n?a.bundledDataSchemas.filter(d=>d.game_code.toUpperCase()!==n):a.bundledDataSchemas,r=(d,u)=>{const m=`${u?"★ [MATCH] ":""}[${d.game_code} v${d.revision}] ${d.game_title} — ${d.table_name} (${d.rows} rows, ${d.stride}B @ ${d.rom_offset_hex})`;return`<option value="${g(d.id)}" data-game-code="${g(d.game_code)}"${u?' data-rom-match="true"':""}>${g(m)}</option>`};i.length>0?(e.innerHTML=`<optgroup label="Matching Loaded ROM (${g(n)})">`+i.map(d=>r(d,!0)).join("")+'</optgroup><optgroup label="Other Flagship Schemas">'+o.map(d=>r(d,!1)).join("")+"</optgroup>",e.value=i[0].id):(e.innerHTML=o.map(d=>r(d,!1)).join(""),s&&a.bundledDataSchemas.some(d=>d.id===s)?e.value=s:e.value=a.bundledDataSchemas[0].id),t.disabled=!1}function Ta(e,t,n,s,i){const o=c("asset-preview-canvas");try{const r=Vt(e,t,n),d=new Blob([r.slice().buffer],{type:"image/jpeg"});i.textContent=`${s.summary} | Standard JPEG ${r.length.toLocaleString()} B`,typeof createImageBitmap=="function"?createImageBitmap(d).then(u=>{const p=Math.max(1,a.zoom);o.width=u.width*p,o.height=u.height*p;const m=o.getContext("2d");m&&(m.imageSmoothingEnabled=!1,m.clearRect(0,0,o.width,o.height),m.drawImage(u,0,0,o.width,o.height)),u.close(),i.textContent=`${s.summary} | Preview ${u.width}x${u.height}px (${p}x)`}).catch(()=>{o.width=1,o.height=1,i.textContent=`${s.summary} (normalized JPEG ${r.length.toLocaleString()} B)`}):(o.width=1,o.height=1)}catch(r){o.width=1,o.height=1,i.textContent=`${s.summary} (JPEG normalize failed: ${String(r)})`}}function Pe(e){const t=c("asset-archive-panel"),n=c("asset-archive-summary"),s=c("asset-archive-badges"),i=c("asset-archive-thead"),o=c("asset-archive-tbody");if(!a.romBytes||e.offset===void 0)return t.style.display="none",null;const r=O(e)||(e.format_id??"");t.style.display="block",f("asset-archive-notice","clear");try{const d=qt(a.romBytes,e.offset,e.size,r);if(n.textContent=d.summary,s.innerHTML=[`<span class="badge badge-info">${g(d.format_id)}</span>`,`<span class="badge">${d.entry_count.toLocaleString()} ${d.kind==="text_table"?"strings":"entries"}</span>`,d.truncated?'<span class="badge badge-warn">Showing first 512</span>':""].filter(Boolean).join(""),d.kind==="text_table"&&Array.isArray(d.strings)){const u=d.format_id==="text.sjis-table";i.innerHTML="<tr><th>#</th><th>Offset</th><th>Len</th><th>Decoded Text</th></tr>",o.innerHTML=d.strings.map(p=>{const m=u?Oa(p.bytes_hex,p.text):p.text;return`<tr data-jump-offset="${p.offset}" style="cursor:pointer;">
            <td class="mono">${p.index}</td>
            <td class="mono">${g(p.offset_hex)}</td>
            <td class="mono">${p.byte_len} B</td>
            <td class="mono" style="white-space:pre-wrap;word-break:break-word;">${g(m)}</td>
          </tr>`}).join("")}else Array.isArray(d.entries)?(i.innerHTML="<tr><th>#</th><th>Name / Value</th><th>Offset</th><th>Size</th><th>Kind / Detail</th></tr>",o.innerHTML=d.entries.map(u=>`<tr data-jump-offset="${u.offset}" style="cursor:pointer;">
            <td class="mono">${u.index}</td>
            <td class="mono">${g(u.name)}</td>
            <td class="mono">${g(u.offset_hex)}</td>
            <td class="mono">${u.size.toLocaleString()}</td>
            <td><span class="badge">${g(u.kind)}</span> <span class="muted mono">${g(u.detail??"")}</span></td>
          </tr>`).join("")):(i.innerHTML="",o.innerHTML='<tr><td class="muted">No sub-entries decoded.</td></tr>');return o.querySelectorAll("tr[data-jump-offset]").forEach(u=>{u.addEventListener("click",()=>{const p=Number(u.dataset.jumpOffset);Number.isFinite(p)&&p>=0&&Me(p)})}),d}catch(d){return n.textContent="Inspection failed",s.innerHTML=`<span class="badge badge-err">${g(r)}</span>`,i.innerHTML="",o.innerHTML="",f("asset-archive-notice","err",`Archive/table inspection failed: ${String(d)}`),null}}function Na(e){const t=c("asset-audio-panel"),n=c("asset-audio-meta"),s=c("asset-audio-player"),i=c("asset-audio-download-btn");if(ne(),!a.romBytes||e.offset===void 0){t.style.display="none";return}t.style.display="block";const o=O(e)||(e.format_id??"audio.pcm-s8"),r=typeof e.mapping?.params?.sample_rate=="number"?Math.max(0,Math.floor(e.mapping.params.sample_rate)):0;try{const d=Wt(a.romBytes,e.offset,e.size,o,r);a.assetAudioWavBytes=d.wav;const u=new Blob([d.wav.slice().buffer],{type:"audio/wav"});a.assetAudioBlobUrl=URL.createObjectURL(u),s.src=a.assetAudioBlobUrl,i.disabled=!1;const p=(d.duration_ms/1e3).toFixed(2);n.textContent=`${d.encoding} • ${d.sample_rate} Hz • ${d.channels}ch • ${d.sample_count.toLocaleString()} samples (${p}s)`,f("asset-audio-notice","clear")}catch(d){n.textContent="Audio decode failed",f("asset-audio-notice","err",`Audio preview failed: ${String(d)}`)}}function We(){a.romBytes=null,a.romName="",a.romInspection=null,a.assetMap=null,a.assetDomain="all",a.assetSearch="",a.selectedAssetId=null,a.selectedPaletteId="",a.subPaletteIndex=0,a.subPaletteCount=1,a.tilesPerRow=0,a.replaceFileBytes=null,a.replaceFileName="",a.selectedTilesetId="",a.hexOffset=0,a.tableScan=null,a.selectedTable=null,a.activeSchemaJson="",a.activeCsvText="",a.modQueue=[],a.savBytes||(a.selectedSaveGameCode=a.saveDefs[0]?.game_code??"",Q()),c("rom-file-input").value="",c("asset-search-input").value="",c("table-schema-textarea").value="",c("table-csv-textarea").value="",c("table-download-schema-btn").disabled=!0,c("table-decode-csv-btn").disabled=!0,c("table-patch-csv-btn").disabled=!0,f("inspector-notice","clear"),f("expand-notice","clear"),f("cnes-notice","clear"),f("asset-notice","clear"),f("asset-action-notice","clear"),f("table-notice","clear"),f("table-csv-notice","clear"),f("mod-studio-notice","clear"),Ge(),qe(),j(),E(),D(),ce(),Ie(),P(),V()}function Re(e,t){a.romBytes=e,a.romName=t,a.assetMap=null,a.assetDomain="all",a.assetSearch="",a.selectedAssetId=null,a.selectedPaletteId="",a.subPaletteIndex=0,a.replaceFileBytes=null,a.replaceFileName="",a.selectedTilesetId="",a.hexOffset=0,a.tableScan=null,a.selectedTable=null,a.activeSchemaJson="",a.activeCsvText="",a.modQueue=[],c("asset-search-input").value="",c("table-schema-textarea").value="",c("table-csv-textarea").value="",c("table-download-schema-btn").disabled=!0,c("table-decode-csv-btn").disabled=!0,c("table-patch-csv-btn").disabled=!0,f("inspector-notice","clear"),f("asset-notice","clear"),f("asset-action-notice","clear"),f("table-notice","clear"),f("table-csv-notice","clear"),f("mod-studio-notice","clear"),Ge();try{a.romInspection=Xt(e),qe();const n=a.romInspection.header.game_code;n&&a.saveDefs.some(i=>i.game_code===n)?(a.selectedSaveGameCode=n,Q()):a.savBytes||(a.selectedSaveGameCode=a.saveDefs[0]?.game_code??"",Q()),j(),E(),D(),ce(),Ie(),P(),V();const s=a.romInspection.sha256;Ba(s).then(i=>{a.romInspection?.sha256===s&&(a.modQueue=i?i.entries:[],P())}).catch(()=>{}),a.activeTab==="audio"&&Ee()}catch(n){We(),f("inspector-notice","err",`ROM inspect failed for "${t}": ${String(n)}`)}}function qe(){const e=c("inspector-empty"),t=c("inspector-body"),n=a.romInspection;if(!n){e.style.display="block",t.style.display="none";return}e.style.display="none",t.style.display="block";const s=n.header;c("inspector-badges").innerHTML=`
    <span class="badge ${n.checksum_ok?"badge-ok":"badge-err"}" data-testid="header-checksum-badge">
      Checksum ${n.checksum_ok?"VALID":"INVALID"} (0x${s.header_checksum.toString(16).toUpperCase().padStart(2,"0")})
    </span>
    <span class="badge ${s.has_nintendo_logo?"badge-ok":"badge-warn"}">
      Logo ${s.has_nintendo_logo?"OK":"Missing"}
    </span>
    ${n.has_save_definition?'<span class="badge badge-info">Save Def Available</span>':""}
  `,c("inspector-header-grid").innerHTML=`
    <div class="kv-item"><div class="kv-label">Title</div><div class="kv-value mono" data-testid="rom-title">${g(s.title||"(empty)")}</div></div>
    <div class="kv-item"><div class="kv-label">Game Code</div><div class="kv-value mono" data-testid="rom-game-code">${g(s.game_code)}</div></div>
    <div class="kv-item"><div class="kv-label">Maker Code</div><div class="kv-value mono" data-testid="rom-maker-code">${g(s.maker_code)}</div></div>
    <div class="kv-item"><div class="kv-label">ROM Size</div><div class="kv-value mono" data-testid="rom-size">${A(n.size)} (${n.size.toLocaleString()} B)</div></div>
    <div class="kv-item"><div class="kv-label">Header Family</div><div class="kv-value mono">${g(s.header_family)}</div></div>
    <div class="kv-item"><div class="kv-label">Version</div><div class="kv-value mono">v1.${s.software_version}</div></div>
    <div class="kv-item"><div class="kv-label">Entry Opcode</div><div class="kv-value mono">${C(s.entry_opcode)}</div></div>
    <div class="kv-item"><div class="kv-label">SHA-256</div><div class="kv-value mono" style="font-size:11px;">${g(n.sha256.slice(0,24))}...</div></div>
  `;const i=n.audio_engines.length>0?n.audio_engines.map(p=>`<div style="margin-bottom:6px;"><span class="badge badge-info">${g(p.label)}</span> <span class="mono muted">${g(p.detail??"")}</span></div>`).join(""):'<div class="muted">No known audio engine detected</div>',o=n.peripherals.length>0?n.peripherals.map(p=>`<span class="badge badge-warn" style="margin-right:6px;">${g(typeof p=="string"?p:JSON.stringify(p))}</span>`).join(""):'<span class="muted">None detected</span>',r=n.sdk_save_tags.length>0?n.sdk_save_tags.map(p=>`<span class="badge badge-ok" style="margin-right:6px;">${g(p.tag)} @ ${g(p.offset_hex)}</span>`).join(""):'<span class="muted">None detected</span>';c("inspector-engines").innerHTML=`
    <div style="margin-bottom:10px;"><div class="kv-label" style="margin-bottom:4px;">Audio Engines</div>${i}</div>
    <div style="margin-bottom:10px;"><div class="kv-label" style="margin-bottom:4px;">Peripherals</div>${o}</div>
    <div><div class="kv-label" style="margin-bottom:4px;">SDK Save Tags</div>${r}</div>
  `;const d=n.free_space,u=n.classic_nes;c("inspector-freespace").innerHTML=`
    <div class="kv-grid" style="margin-bottom:10px;">
      <div class="kv-item">
        <div class="kv-label">Trailing Padding</div>
        <div class="kv-value mono">${d.has_trailing_padding?`${A(d.padding_bytes)} (${g(d.kind??"pad")})`:"None"}</div>
      </div>
      <div class="kv-item">
        <div class="kv-label">Payload / Padding Offset</div>
        <div class="kv-value mono">${C(d.padding_offset)}</div>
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
  `}function ie(){return a.assetMap?a.assetMap.entries.filter(Je):[]}function ke(){return a.assetMap?a.assetMap.entries.filter(e=>U(e)==="images"):[]}function Pa(){if(!a.assetMap)return[];const e=a.assetSearch.trim().toLowerCase();return a.assetMap.entries.filter(t=>{if(a.assetDomain!=="all"&&U(t)!==a.assetDomain)return!1;if(!e)return!0;const n=t.offset!==void 0?C(t.offset).toLowerCase():"",s=(t.format_id??"").toLowerCase(),i=O(t).toLowerCase();return t.id.toLowerCase().includes(e)||n.includes(e)||s.includes(e)||i.includes(e)})}function Ra(){const e=c("asset-domain-tabs"),t=a.assetMap?.entries??[],n=new Map;n.set("all",t.length);for(const s of Oe)s.id!=="all"&&n.set(s.id,0);for(const s of t){const i=U(s);n.set(i,(n.get(i)??0)+1)}e.innerHTML=Oe.map(s=>`
      <button
        class="pill-btn ${a.assetDomain===s.id?"active":""}"
        data-domain="${s.id}"
        data-testid="asset-domain-${s.id}"
      >
        <span>${g(s.label)}</span>
        <span class="pill-count">${n.get(s.id)??0}</span>
      </button>
    `).join(""),e.querySelectorAll(".pill-btn").forEach(s=>{s.addEventListener("click",()=>{a.assetDomain=s.dataset.domain,j()})})}function Ve(){const e=c("palette-select"),t=ie(),n=['<option value="">Grayscale (Default)</option>'];for(const s of t){const i=s.offset!==void 0?C(s.offset):"?";n.push(`<option value="${g(s.id)}" ${s.id===a.selectedPaletteId?"selected":""}>${g(s.id)} (${i}, ${s.size} B)</option>`)}e.innerHTML=n.join("")}function Qe(){const e=c("tilemap-tileset-select"),t=ke();!a.selectedTilesetId&&t.length>0&&(a.selectedTilesetId=t[0].id);const n=['<option value="">Select Tileset...</option>'];for(const s of t){const i=s.offset!==void 0?C(s.offset):"?";n.push(`<option value="${g(s.id)}" ${s.id===a.selectedTilesetId?"selected":""}>${g(s.id)} (${i}, ${s.size} B)</option>`)}e.innerHTML=n.join("")}function ee(e){const t=Math.max(1,Math.floor(e.length/32));a.subPaletteCount=t,a.subPaletteIndex>=t&&(a.subPaletteIndex=0);const n=c("subpalette-select"),s=[];for(let i=0;i<t;i++)s.push(`<option value="${i}" ${i===a.subPaletteIndex?"selected":""}>#${i} (bytes ${i*32}..${(i+1)*32})</option>`);n.innerHTML=s.join("")}const Ke=new Set(["0","1","2","4","8","12","16","24","32"]);function Be(e){const t=c("tiles-per-row-select"),n=c("tiles-per-row-custom"),s=e<=0?0:Math.min(256,Math.max(1,Math.floor(e)));a.tilesPerRow=s;const i=String(s);Ke.has(i)?(t.value=i,n.value=s===0?"":i):(t.value="custom",n.value=i)}function te(){if(!a.romBytes||!a.assetMap||!a.selectedPaletteId)return new Uint8Array(0);const e=a.assetMap.entries.find(t=>t.id===a.selectedPaletteId);if(!e||e.offset===void 0)return new Uint8Array(0);try{return Ae(a.romBytes,e.offset,e.size,q(e))}catch{return new Uint8Array(0)}}function j(){Ra(),Ve(),Qe();const e=Pa(),t=e.slice(0,Ne);c("asset-count-label").textContent=e.length>Ne?`${t.length} / ${e.length} entries (filtered)`:`${e.length} entries`;const n=c("asset-table-body");if(t.length===0){n.innerHTML='<tr><td colspan="4" class="muted">No assets in this view. Load a ROM and click "Generate Asset Map".</td></tr>';return}n.innerHTML=t.map(s=>{const i=s.offset!==void 0?C(s.offset):"—",o=Fe(s),r=O(s)||s.mapping?.opaque_class||s.status,d=o?` <span class="badge badge-codec" title="Outer compression codec">${g(o)}</span>`:"";return`
        <tr class="clickable ${s.id===a.selectedAssetId?"selected":""}" data-asset-id="${g(s.id)}">
          <td class="mono">${g(s.id)}</td>
          <td class="mono">${i}</td>
          <td class="mono">${s.size} B</td>
          <td class="mono">${g(r)}${d}</td>
        </tr>
      `}).join(""),n.querySelectorAll("tr[data-asset-id]").forEach(s=>{s.addEventListener("click",()=>{const i=s.dataset.assetId??null;ae(i)})})}function ae(e){a.selectedAssetId=e;const t=a.assetMap?.entries.find(n=>n.id===e)??null;if(document.querySelectorAll("#asset-table-body tr").forEach(n=>{n.classList.toggle("selected",n.dataset.assetId===e)}),t){const n=ha(t),s=ie();n&&s.some(o=>o.id===n)?a.selectedPaletteId=n:!a.selectedPaletteId&&s.length>0&&!Je(t)&&(a.selectedPaletteId=s[0].id),a.subPaletteIndex=ga(t);const i=va(t);Be(i??0),Ve(),Qe(),t.offset!==void 0&&(a.hexOffset=t.offset,D())}E()}function G(e,t,n,s){const i=c("asset-preview-canvas");i.width=t,i.height=n,i.style.width=`${t*s}px`,i.style.height=`${n*s}px`;const o=i.getContext("2d");if(!o)return;const r=new Uint8ClampedArray(e.byteLength);r.set(e);const d=new ImageData(r,t,n);o.putImageData(d,0,0)}function Xe(){const e=a.assetMap?.entries.find(s=>s.id===a.selectedAssetId)??null;if(!e||!a.romBytes||e.offset===void 0)return;const t=a.assetMap?.entries.find(s=>s.id===a.selectedTilesetId)??null;if(!t||t.offset===void 0){f("asset-action-notice","err","Select a tileset asset to render composite tilemap.");return}const n=c("asset-preview-info");try{const s=te();ee(s);const i=pa(a.romBytes,e.offset,e.size,q(e),t.offset,t.size,q(t),s,a.subPaletteIndex,a.tilemapWidthTiles,a.tilemapIs8bpp);G(i.rgba,i.width,i.height,a.zoom),n.textContent=`Composite Tilemap ${i.width}x${i.height}px (${a.zoom}x) | map=${e.id} + tiles=${t.id} | width=${a.tilemapWidthTiles} tiles | ${a.tilemapIs8bpp?"8bpp":"4bpp"}`,f("asset-action-notice","clear")}catch(s){f("asset-action-notice","err",`Composite render failed: ${String(s)}`)}}function E(){const e=c("asset-selected-meta"),t=c("asset-preview-info"),n=c("asset-extract-btn"),s=c("asset-replace-btn"),i=c("asset-replace-diff-btn"),o=c("asset-queue-mod-btn"),r=c("asset-preview-canvas"),d=c("tilemap-composite-controls"),u=c("schema-editor-panel"),p=c("asset-audio-panel"),m=c("asset-archive-panel"),b=a.assetMap?.entries.find(h=>h.id===a.selectedAssetId)??null;if(!b||!a.romBytes||b.offset===void 0){e.textContent="No asset selected",t.textContent="",n.disabled=!0,s.disabled=!0,i.disabled=!0,o.disabled=!0,d.style.display="none",u.style.display="none",p.style.display="none",m.style.display="none",ne(),r.width=1,r.height=1;return}e.textContent=`${b.id} @ ${C(b.offset)} (${b.size} B)`,n.disabled=!1;const _=!!a.replaceFileBytes;s.disabled=!_,i.disabled=!_,o.disabled=!_;const y=U(b),w=q(b);if(d.style.display=y==="tilemaps"?"flex":"none",p.style.display="none",m.style.display="none",ne(),Se(b)){u.style.display="block";try{const h=JSON.stringify(se(b)),x=ua(a.romBytes,b.offset,b.size,h);c("schema-editor-textarea").value=JSON.stringify(x,null,2),t.textContent=`gba.data.schema (${x.schema_id}, ${x.claimed_bytes} claimed B)`,r.width=1,r.height=1,f("asset-action-notice","clear")}catch(h){t.textContent=`Schema decode failed: ${String(h)}`,f("asset-action-notice","err",`Schema preview failed: ${String(h)}`)}return}else u.style.display="none";if(wa(b)){if(r.width=1,r.height=1,Na(b),Te(b)){const h=Pe(b);t.textContent=h?h.summary:`AUDIO (${b.format_id??"raw-audio"}, ${b.size.toLocaleString()} B)`}else t.textContent=`AUDIO (${b.format_id??"raw-audio"}, ${b.size.toLocaleString()} B)`;f("asset-action-notice","clear");return}if(Te(b)){const h=Pe(b);if(h&&xa(b)&&h.has_visual_preview)if(h.format_id==="gfx.jpeg-jfif")Ta(a.romBytes,b.offset,b.size,h,t);else try{const x=te();ee(x);const B=ge(a.romBytes,b.offset,b.size,h.format_id,x,a.subPaletteIndex,a.tilesPerRow);G(B.rgba,B.width,B.height,a.zoom),t.textContent=`${h.summary} | Preview ${B.width}x${B.height}px (${a.zoom}x)`}catch(x){r.width=1,r.height=1,t.textContent=`${h.summary} (visual preview unavailable: ${String(x)})`}else r.width=1,r.height=1,t.textContent=h?h.summary:`Inspection unavailable for ${b.format_id??b.id}`;f("asset-action-notice","clear");return}try{if(y==="palettes"){const h=Yt(a.romBytes,b.offset,b.size,w);G(h.rgba,h.width,h.height,a.zoom),t.textContent=`Palette: ${h.count} colors (${h.sub_palettes} sub-palettes), ${h.width}x${h.height}px`,f("asset-action-notice","clear")}else if(y==="tilemaps")if(a.selectedTilesetId)Xe();else{const h=te();ee(h);const x=ge(a.romBytes,b.offset,b.size,w,h,a.subPaletteIndex,a.tilesPerRow);G(x.rgba,x.width,x.height,a.zoom),t.textContent=`Raw Tilemap View ${x.width}x${x.height}px — select a Tileset above and click Render Composite.`}else if(y==="images"){const h=te();ee(h);const x=ge(a.romBytes,b.offset,b.size,w,h,a.subPaletteIndex,a.tilesPerRow);G(x.rgba,x.width,x.height,a.zoom),t.textContent=`Rendered ${x.width}x${x.height}px (${a.zoom}x zoom) | format=${w} | sub-palette=#${a.subPaletteIndex} | tiles/row=${a.tilesPerRow===0?"Auto":a.tilesPerRow}`,f("asset-action-notice","clear")}else{const h=Ae(a.romBytes,b.offset,b.size,w);r.width=1,r.height=1;const x=Array.from(h.slice(0,32)).map(B=>B.toString(16).toUpperCase().padStart(2,"0")).join(" ");t.textContent=`${y.toUpperCase()} (${h.length} B decoded) | Head: ${x}`,f("asset-action-notice","clear")}}catch(h){t.textContent=`Preview unavailable: ${String(h)}`}}function ja(e){if(e.length===0)return!0;let t=!0,n=!0;for(let s=0;s<e.length;s++)if(e[s]!==0&&(t=!1),e[s]!==255&&(n=!1),!t&&!n)return!1;return t||n}function Ze(e){const t=(typeof e.field_type=="string"?e.field_type:JSON.stringify(e.field_type)).toLowerCase(),n=t.includes("bytes")||t.includes("opaque"),s=t.includes("string")||t.includes("text"),i=!n&&!s&&(t.includes("u8")||t.includes("u16")||t.includes("u32")||t.includes("i8")||t.includes("i16")||t.includes("i32")||t.includes("int")||t.includes("uint"));let o,r;if(i&&(t.includes("u8")?(o=0,r=255):t.includes("u16")?(o=0,r=65535):t.includes("u32")?(o=0,r=4294967295):t.includes("i8")?(o=-128,r=127):t.includes("i16")?(o=-32768,r=32767):t.includes("i32")&&(o=-2147483648,r=2147483647)),e.constraint&&typeof e.constraint=="object"){const d=e.constraint;if(typeof d.min=="number"&&Number.isFinite(d.min)&&(o=d.min),typeof d.max=="number"&&Number.isFinite(d.max)&&(r=d.max),typeof d.minimum=="number"&&Number.isFinite(d.minimum)&&(o=d.minimum),typeof d.maximum=="number"&&Number.isFinite(d.maximum)&&(r=d.maximum),d.Range&&typeof d.Range=="object"){const u=d.Range;typeof u.min=="number"&&Number.isFinite(u.min)&&(o=u.min),typeof u.max=="number"&&Number.isFinite(u.max)&&(r=u.max)}}return{isNumeric:i,isBytes:n,min:o,max:r}}function Q(){const e=c("save-def-select"),t=a.saveSearch.trim().toLowerCase(),s=(t?a.saveDefs.filter(i=>i.game_code.toLowerCase().includes(t)||i.title.toLowerCase().includes(t)||i.id.toLowerCase().includes(t)):a.saveDefs).slice(0,300);if(a.selectedSaveGameCode&&!s.some(i=>i.game_code===a.selectedSaveGameCode)){const i=a.saveDefs.find(o=>o.game_code===a.selectedSaveGameCode);i&&s.unshift(i)}e.innerHTML=s.map(i=>`<option value="${g(i.game_code)}" ${i.game_code===a.selectedSaveGameCode?"selected":""}>[${g(i.game_code)}] ${g(i.title)} (${g(i.media)}, ${i.field_count} fields)</option>`).join(""),!a.selectedSaveGameCode&&s.length>0&&(a.selectedSaveGameCode=s[0].game_code,e.value=a.selectedSaveGameCode),c("save-export-schema-btn").disabled=!a.selectedSaveGameCode}function we(){if(!(!a.savBytes||!a.selectedSaveGameCode))try{a.savInspection=ze(a.savBytes,a.selectedSaveGameCode),a.savPendingEdits.clear(),oe(),f("save-notice","clear")}catch(e){f("save-notice","err",`Inspect save failed: ${String(e)}`)}}function Da(e){if(e==null)return"";if(typeof e=="number")return Number.isFinite(e)?String(e):"0";if(typeof e=="object"){if(Array.isArray(e))return e.map(s=>{const i=Number(s);return(Number.isFinite(i)?i&255:0).toString(16).toUpperCase().padStart(2,"0")}).join("");const t=e;if(typeof t.kind=="string"&&"value"in t){const s=t.value;if(Array.isArray(s))return s.map(i=>{const o=Number(i);return(Number.isFinite(o)?o&255:0).toString(16).toUpperCase().padStart(2,"0")}).join("");if(typeof s=="number")return Number.isFinite(s)?String(s):"0";if(typeof s=="string"||typeof s=="boolean")return String(s)}const n=Object.keys(t);if(n.length===1){const s=t[n[0]];if(Array.isArray(s)&&n[0].toLowerCase().includes("byte"))return s.map(i=>{const o=Number(i);return(Number.isFinite(o)?o&255:0).toString(16).toUpperCase().padStart(2,"0")}).join("");if(typeof s=="number")return Number.isFinite(s)?String(s):"0";if(typeof s=="string"||typeof s=="boolean")return String(s)}return typeof t.raw=="number"&&Number.isFinite(t.raw)?String(t.raw):JSON.stringify(e)}return String(e)}function Ua(e,t){const n=e.trim(),s=Ze(t);if(s.isBytes){const o=n.replace(/^(0x|hex:)/i,"").replace(/[\s:_-]+/g,"");if(o.length===0||o.length%2!==0||!/^[0-9a-fA-F]+$/.test(o))throw new Error(`Invalid hex value for bytes field "${t.name}": "${e}"`);return o}if(s.isNumeric){if(!/^-?\d+$/.test(n)&&!/^0x[0-9a-f]+$/i.test(n))throw new Error(`Field "${t.name}" expects an integer value, got "${e}"`);const o=/^0x/i.test(n)?parseInt(n,16):Number(n);if(!Number.isSafeInteger(o))throw new Error(`Field "${t.name}" value "${e}" is not a valid integer`);if(s.min!==void 0&&o<s.min)throw new Error(`Field "${t.name}" value ${o} is below minimum ${s.min}`);if(s.max!==void 0&&o>s.max)throw new Error(`Field "${t.name}" value ${o} exceeds maximum ${s.max}`);return o}const i=(typeof t.field_type=="string"?t.field_type:JSON.stringify(t.field_type)).toLowerCase();if(i.includes("string")||i.includes("text"))return e;if(n==="true")return!0;if(n==="false")return!1;if(/^-?\d+$/.test(n)){const o=Number(n);if(Number.isSafeInteger(o))return o}return/^0x[0-9a-f]+$/i.test(n)?parseInt(n,16):e}function oe(){const e=c("save-status-badges"),t=c("save-field-count"),n=c("save-fields-body"),s=c("save-fix-checksums-btn"),i=c("save-apply-btn"),o=c("save-clear-btn"),r=a.savInspection;if(!r){e.innerHTML="",t.textContent="0 fields",n.innerHTML='<tr><td colspan="6" class="muted">Select a game definition and upload a .sav file to inspect &amp; edit fields.</td></tr>',s.disabled=!0,i.disabled=!0,o.disabled=!a.savBytes;return}s.disabled=!1,i.disabled=!1,o.disabled=!1;const d=r.checksums.filter(p=>p.valid===!0||p.ok===!0).length,u=r.magics.filter(p=>p.valid===!0||p.ok===!0).length;if(e.innerHTML=`
    <span class="badge badge-info">${g(r.media)}</span>
    <span class="badge ${r.size_matches?"badge-ok":"badge-warn"}">Size ${r.actual_size} / ${r.size_bytes} B</span>
    <span class="badge ${r.valid?"badge-ok":"badge-err"}" data-testid="save-valid-badge">${r.valid?"VALID":"INVALID"}</span>
    <span class="badge ${u===r.magics.length?"badge-ok":"badge-warn"}">Magics ${u}/${r.magics.length}</span>
    <span class="badge ${d===r.checksums.length?"badge-ok":"badge-err"}" data-testid="save-checksum-badge">Checksums ${d}/${r.checksums.length}</span>
  `,t.textContent=`${r.fields.length} fields`,r.fields.length===0){n.innerHTML='<tr><td colspan="6" class="muted">No mapped fields in this save definition.</td></tr>';return}n.innerHTML=r.fields.map(p=>{const m=a.savPendingEdits.has(p.name)?a.savPendingEdits.get(p.name):Da(p.value),b=m==="NaN"?"0":m,_=typeof p.field_type=="string"?p.field_type:JSON.stringify(p.field_type),y=Ze(p),w=y.isNumeric?"number":"text",h=y.min!==void 0?` min="${y.min}"`:"",x=y.max!==void 0?` max="${y.max}"`:"",B=y.isNumeric?' step="1"':"",T=y.isBytes?' placeholder="HEX bytes e.g. 0A1B"':"";return`
        <tr>
          <td class="mono">${g(p.name)}</td>
          <td class="mono">${C(p.offset,4)}</td>
          <td class="mono">${p.size} B</td>
          <td class="mono muted">${g(_)}</td>
          <td class="mono muted">${g(p.copy_group??"—")}</td>
          <td>
            <input
              type="${w}"${B}${h}${x}${T}
              class="mono save-field-input"
              data-field-name="${g(p.name)}"
              data-testid="save-field-${g(p.name)}"
              value="${g(b)}"
              style="width:100%;min-width:120px;"
            />
          </td>
        </tr>
      `}).join(""),n.querySelectorAll(".save-field-input").forEach(p=>{p.addEventListener("input",()=>{const m=p.dataset.fieldName;m&&a.savPendingEdits.set(m,p.value)})})}function ce(){const e=c("tables-list-body"),t=c("table-count-label"),n=a.tableScan;if(!n){t.textContent="0 tables",e.innerHTML='<tr><td colspan="6" class="muted">Load a ROM and click "Scan Loaded ROM" to discover pointer &amp; record tables.</td></tr>';return}const s=[];for(const o of n.pointer_tables){const r=134217728+o.min_target_offset>>>0;s.push(`
      <tr>
        <td><span class="badge badge-info">pointer</span></td>
        <td class="mono">
          <button class="jump-offset-btn" data-jump-offset="${o.offset}" data-testid="table-jump-offset" title="Jump to table in Hex Inspector">${g(o.offset_hex)}</button>
        </td>
        <td class="mono">${o.entries}</td>
        <td class="mono">4 B</td>
        <td class="mono muted">
          align4=${o.aligned4_percent}% →
          <button class="jump-offset-btn" data-jump-offset="${r}" data-testid="table-jump-target" title="Jump to pointer target in Hex Inspector">${C(r,8)}</button>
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
          <button class="jump-offset-btn" data-jump-offset="${o.offset}" data-testid="table-jump-offset" title="Jump to table in Hex Inspector">${g(o.offset_hex)}</button>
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
    `);const i=n.pointer_tables.length+n.record_tables.length;if(t.textContent=`${i} tables (${n.total_pointer_tables} ptr, ${n.total_record_tables} rec)`,s.length===0){e.innerHTML='<tr><td colspan="6" class="muted">No tables discovered with current settings.</td></tr>';return}e.innerHTML=s.join(""),e.querySelectorAll(".jump-offset-btn").forEach(o=>{o.addEventListener("click",()=>{const r=Number(o.dataset.jumpOffset);Number.isFinite(r)&&Me(r)})}),e.querySelectorAll(".table-export-btn").forEach(o=>{o.addEventListener("click",()=>{if(!a.romBytes)return;const r=o.dataset.kind,d=Number(o.dataset.offset),u=Number(o.dataset.count),p=Number(o.dataset.stride);try{const m=da(a.romBytes,d,u,p,r);a.selectedTable={kind:r,offset:d,count:u,stride:p},a.activeSchemaJson=m,c("table-schema-textarea").value=m,c("table-download-schema-btn").disabled=!1,c("table-decode-csv-btn").disabled=!1,f("table-csv-notice","ok",`Exported ${r} table schema at ${C(d)} (${u} entries).`)}catch(m){f("table-csv-notice","err",`Export schema failed: ${String(m)}`)}})})}function Ye(){return{schema:"gbakit.mod-project/1",romSha256:a.romInspection?.sha256??"",romTitle:a.romInspection?.header.title??"",romGameCode:a.romInspection?.header.game_code??"",entries:[...a.modQueue],updatedAt:new Date().toISOString()}}async function re(){if(a.romInspection?.sha256)try{a.modQueue.length===0?await Aa(a.romInspection.sha256):await ka(Ye())}catch{}}function je(e){const t=a.modQueue.findIndex(n=>n.id===e.id);t>=0?a.modQueue[t]=e:a.modQueue.push(e),P(),re()}function P(){const e=c("mod-studio-count"),t=c("mod-studio-body"),n=a.modQueue.length>0,s=!!(a.romBytes&&a.romInspection);if(e.textContent=`${a.modQueue.length} queued`,c("mod-export-json-btn").disabled=!n||!s,c("mod-clear-btn").disabled=!n,c("mod-build-patch-btn").disabled=!n||!s,c("mod-build-rom-btn").disabled=!n||!s,!n){t.innerHTML='<tr><td colspan="6" class="muted">No queued mods for this ROM. Queue edits from Asset Browser or import a .gbakit-mod.json file.</td></tr>';return}t.innerHTML=a.modQueue.map(i=>`
      <tr data-mod-id="${g(i.id)}">
        <td class="mono">${g(i.id)}</td>
        <td><span class="badge ${i.kind==="schema-json"?"badge-ok":"badge-info"}">${g(i.kind)}</span></td>
        <td class="mono">${C(i.offset,6)}</td>
        <td class="mono">${i.capacity} B</td>
        <td class="mono">${i.allowRelocate?"yes":"no"}</td>
        <td>
          <button class="btn btn-sm btn-danger mod-remove-btn" data-mod-id="${g(i.id)}">Remove</button>
        </td>
      </tr>
    `).join(""),t.querySelectorAll(".mod-remove-btn").forEach(i=>{i.addEventListener("click",()=>{const o=i.dataset.modId;a.modQueue=a.modQueue.filter(r=>r.id!==o),P(),re()})})}function De(){if(!a.romBytes)throw new Error("No ROM loaded");let e=new Uint8Array(a.romBytes);for(const t of a.modQueue)if(t.kind==="asset-bytes"){if(!t.bytesBase64)throw new Error(`Mod "${t.id}" missing bytesBase64`);const n=Ma(t.bytesBase64);e=Ue(e,t.offset,t.capacity,n,t.allowRelocate).rom}else if(t.kind==="schema-json"){if(!t.schemaJson||!t.editsJson)throw new Error(`Schema mod "${t.id}" missing schemaJson or editsJson`);e=xe(e,t.offset,t.capacity,t.schemaJson,t.editsJson)}return e}function za(){return a.audioSoloChannel!==null?~(1<<a.audioSoloChannel)&255:a.audioMuteBits&255}function Ee(){if(!(!a.romBytes||!a.romInspection))try{a.audioDiscovery=ma(a.romBytes),a.audioDiscoveredForSha256=a.romInspection.sha256,a.selectedAudioTrackIndex=a.audioDiscovery.tracks.length>0?a.audioDiscovery.tracks[0].index:null,le(),a.audioDiscovery.tracks.length>0?f("audio-notice","info",`Discovered ${a.audioDiscovery.tracks.length} playable track(s). Select a track and click Render Track WAV.`):f("audio-notice","info","No playable M4A songs or DirectSound PCM samples discovered in this ROM.")}catch(e){f("audio-notice","err",`Audio discovery failed: ${String(e)}`)}}function de(){const e=c("audio-channel-mixer"),t=[];for(let n=0;n<8;n++){const s=(a.audioMuteBits&1<<n)!==0,i=a.audioSoloChannel===n;t.push(`
      <div class="channel-strip">
        <div class="channel-strip-label">Channel ${n}</div>
        <div class="channel-strip-btns">
          <button class="btn btn-sm ${s?"btn-toggle-active":""}" data-audio-mute="${n}" data-testid="audio-mute-ch-${n}">M</button>
          <button class="btn btn-sm ${i?"btn-solo-active":""}" data-audio-solo="${n}" data-testid="audio-solo-ch-${n}">S</button>
        </div>
      </div>
    `)}e.innerHTML=t.join(""),e.querySelectorAll("[data-audio-mute]").forEach(n=>{n.addEventListener("click",()=>{const s=Number(n.dataset.audioMute);a.audioMuteBits^=1<<s,a.audioSoloChannel===s&&(a.audioSoloChannel=null),de()})}),e.querySelectorAll("[data-audio-solo]").forEach(n=>{n.addEventListener("click",()=>{const s=Number(n.dataset.audioSolo);a.audioSoloChannel=a.audioSoloChannel===s?null:s,de()})})}function le(){const e=c("audio-engines-summary"),t=c("audio-track-count"),n=c("audio-tracks-body"),s=c("audio-render-btn"),i=c("audio-download-wav-btn");de();const o=a.audioDiscovery;if(!o){e.innerHTML='<span class="muted">Load a ROM and visit this tab to lazily discover audio engines and tracks.</span>',t.textContent="0 tracks",n.innerHTML='<tr><td colspan="5" class="muted">No audio scan performed yet.</td></tr>',s.disabled=!0,i.disabled=!a.audioWavBytes;return}if(e.innerHTML=o.engines.length>0?o.engines.map(r=>`<span class="badge badge-info">${g(r.label)}</span> <span class="mono muted">${g(r.detail??"")}</span>`).join(" "):'<span class="muted">No named engine banner detected (scanned raw DirectSound chains)</span>',t.textContent=`${o.tracks.length} tracks`,s.disabled=a.selectedAudioTrackIndex===null,i.disabled=!a.audioWavBytes,o.tracks.length===0){n.innerHTML='<tr><td colspan="5" class="muted">No playable tracks found.</td></tr>';return}n.innerHTML=o.tracks.map(r=>`
        <tr class="clickable ${r.index===a.selectedAudioTrackIndex?"selected":""}" data-track-index="${r.index}">
          <td class="mono">${r.index}</td>
          <td class="mono">${g(r.name)}</td>
          <td><span class="badge badge-info">${g(r.engine)}</span></td>
          <td class="mono">${r.channels}</td>
          <td class="mono">${C(r.offset,6)}</td>
        </tr>
      `).join(""),n.querySelectorAll("tr[data-track-index]").forEach(r=>{r.addEventListener("click",()=>{a.selectedAudioTrackIndex=Number(r.dataset.trackIndex),le()})})}function Fa(){if(!(!a.romBytes||a.selectedAudioTrackIndex===null))try{const e=za(),t=ba(a.romBytes,a.selectedAudioTrackIndex,a.audioDurationSec,e);a.audioWavBytes=t,a.audioBlobUrl&&URL.revokeObjectURL(a.audioBlobUrl);const n=new Uint8Array(t.byteLength);n.set(t);const s=new Blob([n],{type:"audio/wav"});a.audioBlobUrl=URL.createObjectURL(s);const i=c("audio-bgm-player");i.src=a.audioBlobUrl,i.load(),c("audio-download-wav-btn").disabled=!1,f("audio-notice","ok",`Rendered Track #${a.selectedAudioTrackIndex} (${A(t.length)}, ${a.audioDurationSec}s, muteMask=0x${e.toString(16).toUpperCase().padStart(2,"0")}).`)}catch(e){f("audio-notice","err",`Audio render failed: ${String(e)}`)}}function Ja(){document.querySelectorAll(".nav-tab").forEach(e=>{e.addEventListener("click",()=>{const t=e.dataset.tab;He(t)})}),z(c("rom-dropzone"),c("rom-file-input"),async e=>{const t=await R(e);Re(t,e.name)}),c("clear-rom-btn").addEventListener("click",()=>{We()}),c("expand-rom-btn").addEventListener("click",()=>{if(!a.romBytes)return;const e=Number(c("expand-size-select").value),t=Number(c("expand-fill-select").value),n=c("expand-load-checkbox").checked;try{const s=na(a.romBytes,e,t,!1),i=a.romName.replace(/\.gba$/i,"")+`_expanded_${s.report.expanded_size}.gba`;I(s.rom,i),f("expand-notice","ok",`Expanded ${A(s.report.original_size)} → ${A(s.report.expanded_size)} (+${A(s.report.added_bytes)} free space at ${C(s.report.free_space_start)}).`),n&&Re(s.rom,i)}catch(s){f("expand-notice","err",`Expand failed: ${String(s)}`)}}),c("cnes-unlock-btn").addEventListener("click",()=>{if(!a.romBytes)return;const e=c("cnes-mirror-only").checked,t=c("cnes-output-mode").value==="ips";try{const n=ia(a.romBytes,e,t),s=a.romName.replace(/\.gba$/i,"")||"rom",i=t?`${s}_unlock.ips`:`${s}_unlocked.gba`;I(n.bytes,i);const o=Array.isArray(n.report.checks_patched)?n.report.checks_patched.length:0;f("cnes-notice","ok",`Generated ${i} (${A(n.bytes.length)}, ${o} check(s) patched).`)}catch(n){f("cnes-notice","err",`Classic NES unlock: ${String(n)}`)}}),c("scan-assets-btn").addEventListener("click",()=>{if(!a.romBytes){f("asset-notice","err","Load a GBA ROM first.");return}try{a.assetMap=Zt(a.romBytes),a.selectedAssetId=null;const e=ie();a.selectedPaletteId=e.length>0?e[0].id:"";const t=ke();a.selectedTilesetId=t.length>0?t[0].id:"",j();const n=a.assetMap.entries.find(s=>U(s)==="images");n?ae(n.id):a.assetMap.entries.length>0&&ae(a.assetMap.entries[0].id),f("asset-notice","ok",`Discovered ${a.assetMap.entries.length} asset entries (${e.length} palettes).`)}catch(e){f("asset-notice","err",`Asset map generation failed: ${String(e)}`)}}),c("import-asset-map-input").addEventListener("change",async e=>{const t=e.target,n=t.files?.[0];if(n)try{const s=await n.text();let i;try{i=JSON.parse(s)}catch(u){throw new Error(`Malformed Asset Map JSON: ${String(u)}`)}if(!i||typeof i!="object"||Array.isArray(i))throw new Error("Invalid Asset Map JSON: root must be an object");const o=i;if(o.schema!=="formatkit.asset-map.v1"||!Array.isArray(o.entries))throw new Error('Invalid Asset Map JSON: expected schema "formatkit.asset-map.v1" with entries[]');a.assetMap=o,a.selectedAssetId=null;const r=ie();a.selectedPaletteId=r.length>0?r[0].id:"";const d=ke();a.selectedTilesetId=d.length>0?d[0].id:"",j(),a.assetMap.entries.length>0?ae(a.assetMap.entries[0].id):E(),f("asset-notice","ok",`Imported Asset Map "${n.name}" (${a.assetMap.entries.length} entries).`)}catch(s){f("asset-notice","err",String(s))}finally{t.value=""}}),c("asset-search-input").addEventListener("input",e=>{a.assetSearch=e.target.value,j()}),c("palette-select").addEventListener("change",e=>{a.selectedPaletteId=e.target.value,a.subPaletteIndex=0,E()}),c("subpalette-select").addEventListener("change",e=>{a.subPaletteIndex=Number(e.target.value),E()}),c("tiles-per-row-select").addEventListener("change",e=>{const t=e.target.value,n=c("tiles-per-row-custom");if(t==="custom"){n.focus();const s=Number.parseInt(n.value,10);Number.isFinite(s)&&s>=1&&s<=256&&(a.tilesPerRow=s,E());return}Be(Number(t)),E()}),c("tiles-per-row-custom").addEventListener("input",e=>{const t=e.target.value.trim();if(t===""){Be(0),E();return}const n=Number.parseInt(t,10);if(!Number.isFinite(n))return;const s=Math.min(256,Math.max(1,n));a.tilesPerRow=s;const i=String(s);c("tiles-per-row-select").value=Ke.has(i)?i:"custom",E()}),c("zoom-select").addEventListener("change",e=>{a.zoom=Number(e.target.value),E()}),c("tilemap-tileset-select").addEventListener("change",e=>{a.selectedTilesetId=e.target.value}),c("tilemap-width-select").addEventListener("change",e=>{a.tilemapWidthTiles=Number(e.target.value)||32}),c("tilemap-8bpp-checkbox").addEventListener("change",e=>{a.tilemapIs8bpp=e.target.checked}),c("tilemap-render-composite-btn").addEventListener("click",()=>{Xe()}),c("hex-jump-btn").addEventListener("click",()=>{if(!a.romBytes)return;const e=c("hex-jump-input").value.trim(),t=(/^0x/i.test(e),parseInt(e,16));!Number.isFinite(t)||t<0||Me(t)}),c("hex-prev-btn").addEventListener("click",()=>{a.romBytes&&(a.hexOffset=Math.max(0,a.hexOffset-$e),D())}),c("hex-next-btn").addEventListener("click",()=>{a.romBytes&&(a.hexOffset=Math.min(Math.max(0,a.romBytes.length-16),a.hexOffset+$e),D())}),c("schema-patch-btn").addEventListener("click",()=>{const e=a.assetMap?.entries.find(s=>s.id===a.selectedAssetId)??null;if(!e||!a.romBytes||e.offset===void 0||!Se(e))return;const t=JSON.stringify(se(e)),n=c("schema-editor-textarea").value;try{const s=xe(a.romBytes,e.offset,e.size,t,n),i=(a.romName.replace(/\.gba$/i,"")||"rom")+`_${e.id}_schema.gba`;I(s,i),f("asset-action-notice","ok",`Patched schema asset ${e.id} → ${i}.`)}catch(s){f("asset-action-notice","err",`Schema patch failed: ${String(s)}`)}}),c("schema-queue-mod-btn").addEventListener("click",()=>{const e=a.assetMap?.entries.find(s=>s.id===a.selectedAssetId)??null;if(!e||!a.romBytes||e.offset===void 0||!Se(e))return;const t=JSON.stringify(se(e)),n=c("schema-editor-textarea").value;try{xe(a.romBytes,e.offset,e.size,t,n),je({id:e.id,kind:"schema-json",label:`${e.id} (schema)`,offset:e.offset,capacity:e.size,allowRelocate:!1,schemaJson:t,editsJson:n,createdAt:new Date().toISOString()}),f("asset-action-notice","ok",`Queued schema edit "${e.id}" into Mod Studio.`)}catch(s){f("asset-action-notice","err",`Schema validation failed: ${String(s)}`)}}),c("asset-extract-btn").addEventListener("click",()=>{const e=a.assetMap?.entries.find(t=>t.id===a.selectedAssetId);if(!(!e||!a.romBytes||e.offset===void 0))try{const t=Ae(a.romBytes,e.offset,e.size,q(e));I(t,`${e.id}.bin`),f("asset-action-notice","ok",`Extracted ${e.id}.bin (${t.length} B).`)}catch(t){f("asset-action-notice","err",`Extract failed: ${String(t)}`)}}),c("asset-replace-input").addEventListener("change",async e=>{const t=e.target.files?.[0];if(!t)return;a.replaceFileBytes=await R(t),a.replaceFileName=t.name;const n=!!a.selectedAssetId;c("asset-replace-btn").disabled=!n,c("asset-replace-diff-btn").disabled=!n,c("asset-queue-mod-btn").disabled=!n,f("asset-action-notice","info",`Loaded replacement: ${t.name} (${a.replaceFileBytes.length} B).`)}),c("asset-replace-btn").addEventListener("click",()=>{const e=a.assetMap?.entries.find(s=>s.id===a.selectedAssetId);if(!e||!a.romBytes||e.offset===void 0||!a.replaceFileBytes)return;const t=c("asset-allow-relocate").checked,n=e.reserved_capacity??e.size;try{const s=Ue(a.romBytes,e.offset,n,a.replaceFileBytes,t),i=(a.romName.replace(/\.gba$/i,"")||"rom")+`_${e.id}_replaced.gba`;I(s.rom,i),f("asset-action-notice","ok",`Replaced ${e.id} → ${C(s.new_offset)} (relocated=${s.relocated}, patched_pointers=${s.patched_pointers}).`)}catch(s){f("asset-action-notice","err",`Replace failed: ${String(s)}`)}}),c("asset-replace-diff-btn").addEventListener("click",()=>{const e=a.assetMap?.entries.find(i=>i.id===a.selectedAssetId);if(!e||!a.romBytes||e.offset===void 0||!a.replaceFileBytes)return;const t=c("asset-allow-relocate").checked,n=e.reserved_capacity??e.size,s=c("asset-patch-format").value;try{const i=fa(a.romBytes,e.offset,n,a.replaceFileBytes,t,s),o=`${a.romName.replace(/\.gba$/i,"")||"rom"}_${e.id}.${s}`;I(i.patch,o),f("asset-action-notice","ok",`Exported ${s.toUpperCase()} patch ${o} (${i.patch.length} B, relocated=${i.relocated}, patched_pointers=${i.patched_pointers}).`)}catch(i){f("asset-action-notice","err",`Patch export failed: ${String(i)}`)}}),c("asset-queue-mod-btn").addEventListener("click",()=>{const e=a.assetMap?.entries.find(s=>s.id===a.selectedAssetId);if(!e||!a.romBytes||e.offset===void 0||!a.replaceFileBytes)return;const t=c("asset-allow-relocate").checked,n=e.reserved_capacity??e.size;je({id:e.id,kind:"asset-bytes",label:`${e.id} (${a.replaceFileName||"replacement"})`,offset:e.offset,capacity:n,allowRelocate:t,bytesBase64:Ca(a.replaceFileBytes),createdAt:new Date().toISOString()}),f("asset-action-notice","ok",`Queued "${e.id}" (${a.replaceFileBytes.length} B) into Mod Studio.`)}),c("save-search-input").addEventListener("input",e=>{a.saveSearch=e.target.value,Q()}),c("save-def-select").addEventListener("change",e=>{a.selectedSaveGameCode=e.target.value,c("save-export-schema-btn").disabled=!a.selectedSaveGameCode,a.savBytes&&we()}),z(c("sav-dropzone"),c("sav-file-input"),async e=>{const t=await R(e);if(ja(t)){f("save-notice","err",`Refused blank save file "${e.name}" (all 0x00 / 0xFF bytes). Existing save buffer preserved.`);return}if(!a.selectedSaveGameCode){f("save-notice","err","Select a save definition before uploading a .sav file.");return}try{const n=ze(t,a.selectedSaveGameCode);a.savBytes=t,a.savName=e.name,a.savInspection=n,a.savPendingEdits.clear(),oe(),V(),f("save-notice","clear")}catch(n){f("save-notice","err",`Inspect save failed for "${e.name}": ${String(n)}. Existing save buffer preserved.`)}}),c("save-clear-btn").addEventListener("click",()=>{a.savBytes=null,a.savName="",a.savInspection=null,a.savPendingEdits.clear(),c("sav-file-input").value="",oe(),V(),f("save-notice","clear")}),c("save-fix-checksums-btn").addEventListener("click",()=>{if(!(!a.savBytes||!a.selectedSaveGameCode))try{const e=aa(a.savBytes,a.selectedSaveGameCode);a.savBytes=e,we(),f("save-notice","ok",`Checksums repaired for ${a.selectedSaveGameCode}.`)}catch(e){f("save-notice","err",`Fix checksums failed: ${String(e)}`)}}),c("save-apply-btn").addEventListener("click",()=>{if(!(!a.savBytes||!a.selectedSaveGameCode||!a.savInspection))try{const e={};for(const[s,i]of a.savPendingEdits.entries()){const o=a.savInspection.fields.find(r=>r.name===s);o&&(e[s]=Ua(i,o))}const t=ta(a.savBytes,a.selectedSaveGameCode,e);a.savBytes=t;const n=(a.savName.replace(/\.sav$/i,"")||a.selectedSaveGameCode)+"_edited.sav";I(t,n),we(),f("save-notice","ok",`Patched ${Object.keys(e).length} field(s) & re-signed checksums → ${n}.`)}catch(e){f("save-notice","err",`Patch save failed: ${String(e)}`)}}),c("save-export-schema-btn").addEventListener("click",()=>{if(a.selectedSaveGameCode)try{const e=sa(a.selectedSaveGameCode);_e(e,`${a.selectedSaveGameCode.toLowerCase()}.schema.json`,"application/json"),f("save-notice","ok",`Exported formatkit.schema/1 JSON for ${a.selectedSaveGameCode}.`)}catch(e){f("save-notice","err",`Export schema failed: ${String(e)}`)}}),c("table-scan-btn").addEventListener("click",()=>{if(!a.romBytes){f("table-notice","err","Load a GBA ROM first.");return}const e=c("table-scan-kind").value,t=Number(c("table-min-entries").value)||4;try{a.tableScan=ra(a.romBytes,e,t,100),ce(),f("table-notice","ok",`Found ${a.tableScan.total_pointer_tables} pointer table(s) and ${a.tableScan.total_record_tables} record table(s).`)}catch(n){f("table-notice","err",`Table scan failed: ${String(n)}`)}}),c("table-schema-textarea").addEventListener("input",()=>{const e=c("table-schema-textarea").value.trim().length>0;c("table-download-schema-btn").disabled=!e,c("table-decode-csv-btn").disabled=!e||!a.romBytes}),c("bundled-schema-load-btn").addEventListener("click",()=>{const t=c("bundled-schema-select").value;if(t)try{const n=Kt(t);a.activeSchemaJson=n,c("table-schema-textarea").value=n,c("table-download-schema-btn").disabled=!1,c("table-decode-csv-btn").disabled=!a.romBytes;const s=a.bundledDataSchemas.find(o=>o.id===t),i=s?`${s.game_title} [${s.game_code}] — ${s.table_name} (${s.rows} rows, ${s.stride}B @ ${s.rom_offset_hex})`:t;f("table-csv-notice","ok",`Loaded bundled schema: ${i}.`)}catch(n){f("table-csv-notice","err",`Failed to load bundled schema: ${String(n)}`)}}),c("table-download-schema-btn").addEventListener("click",()=>{const e=c("table-schema-textarea").value.trim();if(!e)return;const t=a.selectedTable?C(a.selectedTable.offset):"table";_e(e,`table_${t}.schema.json`,"application/json")}),c("table-decode-csv-btn").addEventListener("click",()=>{if(!a.romBytes)return;const e=c("table-schema-textarea").value.trim();if(!e){f("table-csv-notice","err","Export or paste a formatkit.schema/1 JSON first.");return}try{const t=ca(a.romBytes,e);a.activeCsvText=t,c("table-csv-textarea").value=t,c("table-patch-csv-btn").disabled=!1;const n=t.trim().split(/\r?\n/).length;f("table-csv-notice","ok",`Decoded ${Math.max(0,n-1)} CSV row(s).`)}catch(t){f("table-csv-notice","err",`CSV decode failed: ${String(t)}`)}}),c("table-patch-csv-btn").addEventListener("click",()=>{if(!a.romBytes)return;const e=c("table-schema-textarea").value.trim(),t=c("table-csv-textarea").value;try{const n=la(a.romBytes,e,t),s=(a.romName.replace(/\.gba$/i,"")||"rom")+"_csv_patched.gba";I(n,s),f("table-csv-notice","ok",`Patched ROM from CSV (${A(n.length)}) → ${s}.`)}catch(n){f("table-csv-notice","err",`CSV patch failed: ${String(n)}`)}}),z(c("patch-apply-orig-drop"),c("patch-apply-orig-input"),async e=>{a.patchApplyOrigBytes=await R(e),a.patchApplyOrigName=e.name,c("patch-apply-orig-label").textContent=`${e.name} (${A(a.patchApplyOrigBytes.length)})`}),z(c("patch-apply-patch-drop"),c("patch-apply-patch-input"),async e=>{a.patchApplyPatchBytes=await R(e),a.patchApplyPatchName=e.name,c("patch-apply-patch-label").textContent=`${e.name} (${A(a.patchApplyPatchBytes.length)})`}),c("patch-apply-use-loaded-btn").addEventListener("click",()=>{if(!a.romBytes){f("patch-apply-notice","err","No ROM currently loaded.");return}a.patchApplyOrigBytes=a.romBytes,a.patchApplyOrigName=a.romName,c("patch-apply-orig-label").textContent=`${a.romName} (${A(a.romBytes.length)})`}),c("patch-apply-btn").addEventListener("click",()=>{if(!a.patchApplyOrigBytes||!a.patchApplyPatchBytes){f("patch-apply-notice","err","Load both an Original ROM and a Patch file.");return}try{const e=oa(a.patchApplyOrigBytes,a.patchApplyPatchBytes),t=(a.patchApplyOrigName.replace(/\.gba$/i,"")||"rom")+"_patched.gba";I(e,t),f("patch-apply-notice","ok",`Applied ${a.patchApplyPatchName} → ${t} (${A(e.length)}).`)}catch(e){f("patch-apply-notice","err",`Apply patch failed: ${String(e)}`)}}),z(c("patch-create-orig-drop"),c("patch-create-orig-input"),async e=>{a.patchCreateOrigBytes=await R(e),a.patchCreateOrigName=e.name,c("patch-create-orig-label").textContent=`${e.name} (${A(a.patchCreateOrigBytes.length)})`}),z(c("patch-create-mod-drop"),c("patch-create-mod-input"),async e=>{a.patchCreateModBytes=await R(e),a.patchCreateModName=e.name,c("patch-create-mod-label").textContent=`${e.name} (${A(a.patchCreateModBytes.length)})`}),c("patch-create-btn").addEventListener("click",()=>{if(!a.patchCreateOrigBytes||!a.patchCreateModBytes){f("patch-create-notice","err","Load both Original and Modified ROMs.");return}const e=c("patch-create-format").value;try{const t=Le(a.patchCreateOrigBytes,a.patchCreateModBytes,e),n=`${a.patchCreateOrigName.replace(/\.gba$/i,"")||"patch"}.${e}`;I(t,n),f("patch-create-notice","ok",`Created ${e.toUpperCase()} patch (${t.length} B) → ${n}.`)}catch(t){f("patch-create-notice","err",`Create patch failed: ${String(t)}`)}}),c("mod-export-json-btn").addEventListener("click",()=>{if(!a.romInspection||a.modQueue.length===0)return;const e=Ia(Ye()),t=a.romName.replace(/\.gba$/i,"")||a.romInspection.header.game_code||"project";_e(e,`${t}.gbakit-mod.json`,"application/json"),f("mod-studio-notice","ok",`Exported ${a.modQueue.length} mod(s) to ${t}.gbakit-mod.json.`)}),c("mod-import-json-input").addEventListener("change",async e=>{const t=e.target,n=t.files?.[0];if(n)try{const s=await n.text(),i=Ea(s,a.romInspection?.sha256);a.modQueue=i.entries,P(),await re(),f("mod-studio-notice","ok",`Imported ${i.entries.length} mod(s) from ${n.name}.`)}catch(s){f("mod-studio-notice","err",`Import rejected: ${String(s)}`)}finally{t.value=""}}),c("mod-clear-btn").addEventListener("click",()=>{a.modQueue=[],P(),re(),f("mod-studio-notice","info","Cleared mod queue.")}),c("mod-build-patch-btn").addEventListener("click",()=>{if(!a.romBytes||a.modQueue.length===0)return;const e=c("mod-build-format").value;try{const t=De(),n=Le(a.romBytes,t,e),s=`${a.romName.replace(/\.gba$/i,"")||"mod"}_combined.${e}`;I(n,s),f("mod-studio-notice","ok",`Built combined ${e.toUpperCase()} patch (${n.length} B from ${a.modQueue.length} mod(s)) → ${s}.`)}catch(t){f("mod-studio-notice","err",`Build combined patch failed: ${String(t)}`)}}),c("mod-build-rom-btn").addEventListener("click",()=>{if(!(!a.romBytes||a.modQueue.length===0))try{const e=De(),t=`${a.romName.replace(/\.gba$/i,"")||"mod"}_combined.gba`;I(e,t),f("mod-studio-notice","ok",`Built patched ROM (${A(e.length)} from ${a.modQueue.length} mod(s)) → ${t}.`)}catch(e){f("mod-studio-notice","err",`Build patched ROM failed: ${String(e)}`)}}),c("audio-duration-select").addEventListener("change",e=>{a.audioDurationSec=Number(e.target.value)||5}),c("audio-rescan-btn").addEventListener("click",()=>{if(!a.romBytes){f("audio-notice","err","Load a GBA ROM first.");return}Ee()}),c("audio-render-btn").addEventListener("click",()=>{Fa()}),c("audio-download-wav-btn").addEventListener("click",()=>{if(!a.audioWavBytes||a.selectedAudioTrackIndex===null)return;const e=a.romName.replace(/\.gba$/i,"")||"gba";I(a.audioWavBytes,`${e}_track_${a.selectedAudioTrackIndex}.wav`,"audio/wav")}),c("audio-reset-mixer-btn").addEventListener("click",()=>{a.audioMuteBits=0,a.audioSoloChannel=null,de()}),c("asset-audio-play-btn").addEventListener("click",()=>{const e=c("asset-audio-player");e.src&&(e.currentTime=0,e.play().catch(()=>{}))}),c("asset-audio-stop-btn").addEventListener("click",()=>{const e=c("asset-audio-player");e.pause(),e.currentTime=0}),c("asset-audio-download-btn").addEventListener("click",()=>{!a.assetAudioWavBytes||!a.selectedAssetId||I(a.assetAudioWavBytes,`${a.selectedAssetId}.wav`,"audio/wav")})}async function Ha(){La(),Ja(),await Jt(),a.version=Ht(),a.formatCount=Gt(),a.saveDefs=ea(),a.bundledDataSchemas=Qt(),c("save-def-count").textContent=a.saveDefs.length.toLocaleString(),Q(),Ie(),j(),D(),oe(),ce(),P(),le(),V();const e=new URLSearchParams(window.location.search).get("slug")?.trim();e&&f("inspector-notice","info",`Selected ROM: ${e} — drop your .gba file to inspect.`)}Ha().catch(e=>{console.error("Gbakit Workbench bootstrap error:",e);const t=document.getElementById("app");t&&(t.innerHTML=`<div class="main-content"><div class="notice notice-err" role="alert">Failed to initialize gbakit-wasm: ${g(String(e))}</div></div>`)});
