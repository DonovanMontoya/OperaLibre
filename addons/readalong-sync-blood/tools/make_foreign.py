#!/usr/bin/env python3
"""make_foreign.py ESPEAK_FOLDER DIR   twelve recordings in six languages in which the start of every word is known, as make_known.py
writes them (NAME.wav, .txt, .json) for score.py. eSpeak NG speaks them and says when each word begins; it does not say when one ends.
Its second voice breathes at random, so compare two programs on the same twelve.
ESPEAK_FOLDER holds libespeak-ng.so.1 and espeak-ng-data, as the Python package `espeakng-loader` unpacks them."""
import ctypes as c, json, pathlib, re, sys, wave
TEXTS = {
    'de': "Am Morgen ging der alte Müller langsam zum Fluss hinunter. Das Wasser war kalt und klar, und die Vögel sangen in den Bäumen. Er setzte sich auf einen Stein und dachte an seine Kinder, die weit fort in der Stadt lebten. Plötzlich hörte er Schritte hinter sich. Ein junger Mann mit einem schweren Koffer blieb stehen und fragte nach dem Weg. Der Müller zeigte ihm die Brücke und wünschte ihm eine gute Reise.",
    'fr': "Le matin, le vieux pêcheur descendit lentement vers la rivière. L'eau était froide et claire, et les oiseaux chantaient dans les arbres. Il s'assit sur une pierre et pensa à ses enfants qui vivaient loin dans la grande ville. Soudain, il entendit des pas derrière lui. Un jeune homme avec une lourde valise s'arrêta et demanda son chemin. Le pêcheur lui montra le pont et lui souhaita un bon voyage.",
    'es': "Por la mañana el viejo pescador bajó despacio hasta el río. El agua estaba fría y clara, y los pájaros cantaban en los árboles. Se sentó sobre una piedra y pensó en sus hijos, que vivían lejos en la gran ciudad. De pronto oyó pasos detrás de él. Un hombre joven con una maleta pesada se detuvo y preguntó por el camino. El pescador le mostró el puente y le deseó un buen viaje.",
    'it': "La mattina il vecchio pescatore scese lentamente verso il fiume. L'acqua era fredda e chiara, e gli uccelli cantavano sugli alberi. Si sedette su una pietra e pensò ai suoi figli, che vivevano lontano nella grande città. All'improvviso sentì dei passi dietro di sé. Un giovane uomo con una valigia pesante si fermò e chiese la strada. Il pescatore gli mostrò il ponte e gli augurò buon viaggio.",
    'nl': "In de ochtend liep de oude visser langzaam naar de rivier. Het water was koud en helder, en de vogels zongen in de bomen. Hij ging op een steen zitten en dacht aan zijn kinderen, die ver weg in de grote stad woonden. Plotseling hoorde hij stappen achter zich. Een jonge man met een zware koffer bleef staan en vroeg naar de weg. De visser wees hem de brug en wenste hem een goede reis.",
    'pl': "Rano stary rybak powoli zszedł nad rzekę. Woda była zimna i czysta, a ptaki śpiewały na drzewach. Usiadł na kamieniu i pomyślał o swoich dzieciach, które mieszkały daleko w wielkim mieście. Nagle usłyszał za sobą kroki. Młody mężczyzna z ciężką walizką zatrzymał się i zapytał o drogę. Rybak pokazał mu most i życzył mu dobrej podróży."}
if len(sys.argv) != 3: sys.exit(__doc__)
folder, out = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2]); out.mkdir(parents=True, exist_ok=True)

class Event(c.Structure): _fields_ = [('type', c.c_int), ('id', c.c_uint), ('text_position', c.c_int), ('length', c.c_int), ('audio_position', c.c_int), ('sample', c.c_int), ('user_data', c.c_void_p), ('name', c.c_char * 8)]
sound, begins = bytearray(), {}
@c.CFUNCTYPE(c.c_int, c.POINTER(c.c_short), c.c_int, c.POINTER(Event))
def take(samples, n, event):
    if samples and n > 0: sound.extend(c.string_at(samples, n * 2))
    i = 0
    while event[i].type:
        if event[i].type == 1: begins.setdefault(event[i].text_position - 1, event[i].audio_position / 1000)
        i += 1
    return 0
espeak = c.CDLL(str(folder / 'libespeak-ng.so.1')); rate = espeak.espeak_Initialize(1, 0, str(folder / 'espeak-ng-data').encode(), 0); espeak.espeak_SetSynthCallback(take)
if rate < 0: sys.exit('make_foreign.py: eSpeak NG does not start')
for language, text in TEXTS.items():
    for voice, speed in (('', 150), ('+f3', 175)):
        sound.clear(); begins.clear(); said = text.encode()
        if espeak.espeak_SetVoiceByName((language + voice).encode()): sys.exit(f'make_foreign.py: no voice {language}{voice}')
        espeak.espeak_SetParameter(1, speed, 0); espeak.espeak_Synth(said, len(said) + 1, 0, 1, 0, 1, None, None); espeak.espeak_Synchronize()
        name = language + voice.replace('+', '_'); sentence, rows = 0, []
        for m in re.finditer(r'\S+', text):
            rows.append({'at': m.start(), 'text': m.group(), 'start': begins.get(m.start()), 'end': None, 'sentence': sentence, 'read': True}); sentence += m.group()[-1] in '.!?'
        with wave.open(str(out / f'{name}.wav'), 'wb') as f: f.setnchannels(1); f.setsampwidth(2); f.setframerate(rate); f.writeframes(bytes(sound))
        (out / f'{name}.txt').write_text(text, encoding='utf-8'); (out / f'{name}.json').write_text(json.dumps(rows))
        print(f'{name:6} {len(sound) / 2 / rate:5.1f} s, {len(rows)} words, {sum(r["start"] is not None for r in rows)} starts known')
