import {promptVisible} from '../extension/prompt.js';
const box = {visible:true, mapped:true, opacity:255};
const dialog = {_activePage:box, _promptBox:box, _authPrompt:{mapped:true}};
const shield = {locked:true, _isGreeter:false, _dialog:dialog,
    _shortLightbox:{visible:false}, _longLightbox:{visible:false}};
function check(expected) {
    if (promptVisible(shield) !== expected) throw Error(`expected ${expected}`);
}
check(true);
for (const [obj, key, value] of [[shield,'locked',false], [shield,'_isGreeter',true],
    [shield._shortLightbox,'visible',true], [shield._longLightbox,'visible',true],
    [dialog,'_activePage',{}], [dialog,'_authPrompt',null], [box,'mapped',false],
    [box,'opacity',0], [shield,'_dialog',null], [shield,'_shortLightbox',null]]) {
    const saved = obj[key]; obj[key] = value; check(false); obj[key] = saved;
}
check(true);
print('Prompt visibility checks passed');
