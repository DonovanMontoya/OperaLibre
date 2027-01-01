import assert from "node:assert/strict";
import test from "node:test";
import type { ChapterNote } from "../src/api.ts";
import {
  chapterStart, defineWords, type DictionaryIndex, findEntry, glossaryEntries, isOwnTerm, noteEntries, ownEntries, plainLookup, wordSet
} from "../src/bookDictionary.ts";
import type { Highlight } from "../src/highlights.ts";

const chapter = (index: number, lines: Pick<ChapterNote, "people" | "terms" | "dictionary">, title = `Chapter ${index + 1}`): ChapterNote => ({
  index, title, startSeconds: index * 100, endSeconds: (index + 1) * 100, source: "ebook", charactersOfText: 1, ...lines
});
const marked = (text: string, note: string | null, updatedAt = "2026-01-01T00:00:00Z"): Highlight => ({
  id: text, bookId: "book", companionId: null, cfi: "epubcfi(/6/2!/4/2/1:0)", text, chapter: null, note, createdAt: updatedAt, updatedAt
});

/** Selects `words` where they first appear in `text`. */
function lookUp(index: DictionaryIndex, text: string, words: string, position = 100) {
  const start = text.indexOf(words);
  assert.ok(start >= 0, `"${words}" is in the text`);
  return findEntry(index, { text, start, end: start + words.length }, position)?.definition ?? null;
}

const invented = noteEntries([
  chapter(0, {
    terms: ["Cartar: a keeper of maps.", "Amber Wardens: an old order.", "The Voice: a kind of singing.", "no colon here"],
    people: ["Tomas Velling (Ash'Kel): the miller's son.", "Lady Corin: his mother.", "Bram Sorrel: Keeper of the Lamps."]
  }),
  chapter(1, {
    terms: ["Cartar: said again, differently.", "Tarn-Ivo: the lake."],
    people: ["Oren Velling: the miller, who leaves here."]
  })
]);

test("a word is explained by the chapter that introduces it", () => {
  assert.equal(lookUp(invented, "He was a Cartar, she knew.", "Cartar,"), "a keeper of maps.");
  assert.equal(lookUp(invented, "the Cartar’s eyes", "Cartar’s", 500), "a keeper of maps.");
  assert.equal(lookUp(invented, "CARTARS all", "CARTARS"), "a keeper of maps.");
  assert.equal(lookUp(invented, "Car\u00ADtar", "Car\u00ADtar"), "a keeper of maps.");
  assert.equal(lookUp(invented, "She used the Voice on him", "the Voice"), "a kind of singing.");
  assert.equal(lookUp(invented, "He walked away", "walked"), null);
});

test("one word of a longer name finds it only beside the rest", () => {
  assert.equal(lookUp(invented, "a Amber Wardens elder", "Amber"), "an old order.");
  assert.equal(lookUp(invented, "a Amber Wardens elder", "Wardens"), "an old order.");
  assert.equal(lookUp(invented, "an amber glow", "amber"), null);
  assert.equal(lookUp(invented, "part of a wor", "wor"), null);
});

test("nothing is said about chapters that are still ahead", () => {
  const worm = "Tarn-Ivo rose";
  assert.equal(lookUp(invented, worm, "Tarn-Ivo", 199), null);
  assert.equal(lookUp(invented, worm, "Tarn-Ivo", 200), "the lake.");
  assert.equal(lookUp(invented, "Oren Velling stood", "Oren", 199), null);
  assert.equal(lookUp(invented, "Oren Velling stood", "Oren", 200), "the miller, who leaves here.");
});

test("a lone name finds a person when it can only be one", () => {
  assert.equal(lookUp(invented, "Sorrel nodded", "Sorrel", 100), "Keeper of the Lamps.");
  assert.equal(lookUp(invented, "Corin nodded", "Corin", 100), "his mother.");
  assert.equal(lookUp(invented, "They call him Ash’Kel", "Ash’Kel", 100), "the miller's son.");
  assert.equal(lookUp(invented, "an Velling", "Velling", 100), "the miller's son.");
  assert.equal(lookUp(invented, "an Velling", "Velling", 200), null);
  assert.equal(lookUp(invented, "the Lady smiled", "Lady", 100), null);
});

test("the reader's own words come first, then the glossary, then the notes", () => {
  const glossary = glossaryEntries([{ term: "CARTAR", definition: "from the glossary" }, { term: "OSTREL, MARTEN", definition: "the ferryman" }]);
  const own = ownEntries([marked("Cartar,", "mine"), marked("he said", "a clue"), marked("a whole line about a Cartar", "long"), marked("Voice", null)]);
  assert.equal(lookUp([...glossary, ...invented], "a Cartar", "Cartar"), "from the glossary");
  assert.equal(lookUp([...own, ...glossary, ...invented], "a Cartar", "Cartar"), "mine");
  assert.equal(lookUp(glossary, "Marten Ostrel", "Marten"), "the ferryman");
  assert.equal(lookUp(own, "What he said next", "said"), null);
  assert.equal(lookUp(own, "What he said next", "he said"), "a clue");
  assert.equal(isOwnTerm("one two three four five"), false);
});

test("a list of characters answers to one of their names, a glossary does not", () => {
  const entries = [{ term: "Wenna Castellane", definition: "the clerk" }, { term: "Lantern of Dusk", definition: "a festival" }];
  assert.equal(lookUp(glossaryEntries(entries), "Lantern light", "Lantern"), null);
  assert.equal(lookUp(glossaryEntries(entries.map((entry) => ({ ...entry, person: true }))), "Wenna sighed", "Wenna"), "the clerk");
});

test("a definition says more as the book goes on, and never more than has been heard", () => {
  const said = (intro: string, known: string) => [{ name: "Doctor Pell", person: true, intro, known }];
  const notes = noteEntries([
    chapter(0, { people: ["Pell: old style, unused"], dictionary: said("The village doctor.", "The village doctor, who keeps bees.") }),
    chapter(1, {}),
    chapter(2, { dictionary: said("The doctor.", "The doctor who built the bridge.") })
  ]);
  const at = (seconds: number) => lookUp(notes, "Pell sighed", "Pell", seconds);
  assert.equal(at(10), "The village doctor.");
  assert.equal(at(100), "The village doctor, who keeps bees.");
  assert.equal(at(250), "The village doctor, who keeps bees.");
  assert.equal(at(300), "The doctor who built the bridge.");
});

const defined = (index: DictionaryIndex, word: string, read: string | null, english = true, position = 0) =>
  defineWords(index, { text: word, start: 0, end: word.length }, position, read === null ? null : { words: wordSet(read), english });

const printed = glossaryEntries([
  { term: "ILSE HARROW", definition: "A noblewoman of the city. Once promised to Edric, she sought the Hollow. Mara killed her." },
  { term: "EDRIC LOWE", definition: "A lord." }, { term: "THE HOLLOW", definition: "A mist." }, { term: "MARA VESS", definition: "A clerk." },
  { term: "AMBER WARDEN", definition: "One who keeps the lamps." },
  { term: "BRAM SORREL", definition: "A carter. He marries Mara. He joins the Amber Wardens. He drives to Ostrel. Mara trusts him. Dr. Quill does not. After his death the road closed. He becomes king." }
]);

test("a printed glossary keeps back fates and names the reader has not met", () => {
  const ilse = (read: string) => defined(printed, "Ilse Harrow", read)?.definition;
  assert.equal(ilse(""), "A noblewoman of the city.");
  assert.equal(ilse("She bowed to Edric."), "A noblewoman of the city.");
  assert.equal(ilse("Lord Edric feared the Hollow."), "A noblewoman of the city. Once promised to Edric, she sought the Hollow.");
  assert.match(defined(printed, "Ilse Harrow", "Edric, Mara, the Hollow")?.withheld ?? "", /Mara killed her/);
  assert.equal(defined(printed, "Hollow", "")?.withheld, undefined);
  assert.match(defined(printed, "Ilse Harrow", null)?.definition ?? "", /Mara killed her/);
});

test("a name is noticed by one of its words, in the plural, unlisted, or first in its sentence", () => {
  const bram = (read: string) => defined(printed, "Bram Sorrel", read)?.definition;
  assert.equal(bram(""), "A carter.");
  assert.equal(bram("the amber warden"), "A carter. He joins the Amber Wardens.");
  assert.equal(bram("in Ostrel"), "A carter. He drives to Ostrel.");
  assert.equal(bram("said Mara"), "A carter. He marries Mara. Mara trusts him.");
  assert.equal(bram("old Quill"), "A carter. Dr. Quill does not.");
});

test("an ordinary glossary stays readable early in a book", () => {
  const entries = [
    ["ASHMARK", "A scar left by the burning rite."], ["BELLMASTER", "The officer who rings the hours. Each town has one."],
    ["CARTAR", "A keeper of maps; also “The Folded Ones” in old songs."], ["DROWNING DAY", "A spring festival. I have seen it only once."],
    ["FERRY TOLL", "A tax on crossings, paid in salt."], ["GREY SALT", "Salt from the northern flats, used as money."],
    ["HALL OF OARS", "The seat of the river council in Ostrel."], ["LAMPWRIGHT", "A maker of lamps. Lampwrights serve seven years before they are paid."],
    ["ORREN PELL", "The ferry keeper. Brother of Mara. He dies at the ford."], ["TIDE COURT", "A court that sits at low water. Its rulings last until the next tide."]
  ];
  const index = glossaryEntries(entries.map(([term, definition]) => ({ term, definition })));
  const read = "The ferry was late, and I stood in the salt wind. They rang the bell over the river, a tide of old folded sails.";
  const results = entries.map(([term]) => defined(index, term, read));
  assert.equal(results.filter((entry) => !entry?.withheld).length, 7);
  assert.deepEqual(results.filter((entry) => !entry?.definition).map((entry) => entry?.term), ["HALL OF OARS"]);
});

test("another name for someone is not given away by the heading", () => {
  const index = glossaryEntries([{ term: "Bram Sorrel (the Grey Ferryman)", definition: "A carter.", person: true }]);
  const ferryman = defined(index, "Ferryman", "a boat came");
  assert.deepEqual([ferryman?.term, ferryman?.definition], ["Ferryman", ""]);
  assert.equal(ferryman?.withheld, "Bram Sorrel (the Grey Ferryman): A carter.");
  assert.equal(defined(index, "Ferryman", "Bram drove")?.definition, "A carter.");
});

test("a glossary in another language is held back whole until the book is finished", () => {
  const index = glossaryEntries([{ term: "Bram", definition: "Ein Fuhrmann. Er stirbt am Ende." }]);
  assert.equal(defined(index, "Bram", "Bram", false)?.definition, "");
  assert.equal(defined(index, "Bram", null, false)?.definition, "Ein Fuhrmann. Er stirbt am Ende.");
});

test("a safe chapter note beats a glossary with nothing left to say", () => {
  const index = [...glossaryEntries([{ term: "Cartar", definition: "Killed by Mara." }]), ...invented];
  assert.equal(defined(index, "Cartar", "", true, 100)?.source, "notes");
  assert.equal(defined(index, "Cartar", "", true, 0)?.withheld, "Killed by Mara.");
  assert.equal(defined(index, "Cartar", null, true, 100)?.source, "glossary");
});

test("one person written two ways is still one person", () => {
  const person = (name: string) => ({ name, person: true, intro: "", known: `known as ${name}` });
  const notes = noteEntries([chapter(0, { dictionary: [person("Tomas Velling")] }), chapter(1, { dictionary: [person("Tomas J. Velling")] })]);
  const cast = glossaryEntries([{ term: "VELLING, TOMAS", definition: "a miller", person: true }]);
  assert.equal(lookUp(notes, "Velling left", "Velling", 200), "known as Tomas J. Velling");
  assert.equal(lookUp([...cast, ...notes], "Tomas left", "Tomas", 200), "a miller");
});

test("an ordinary word is not taken for a person's name", () => {
  const index = glossaryEntries([{ term: "Will", definition: "a boy", person: true }]);
  assert.equal(lookUp(index, "she will go", "will"), null);
  assert.equal(lookUp(index, "then Will left", "Will"), "a boy");
});

test("a short word run into the next does not hide it", () => {
  const index = glossaryEntries([{ term: "Ordre noir", definition: "a guild" }, { term: "O'Dare", definition: "a clan" }]);
  assert.equal(lookUp(index, "de l’Ordre noir", "l’Ordre"), "a guild");
  assert.equal(lookUp(index, "the O’Dare hall", "O’Dare"), "a clan");
});

test("words written without spaces match as they are selected", () => {
  const notes = noteEntries([chapter(0, { terms: ["香料：山里的物质。"] })]);
  assert.equal(lookUp(notes, "他看见香料了", "香料"), "山里的物质。");
});

test("the chapter on the page counts as reached when its title fits one chapter", () => {
  const chapters = [chapter(0, {}), chapter(1, {}, "Chapter 2: The Hunt"), chapter(2, {}, "Interlude"), chapter(3, {}, "Interlude")];
  assert.equal(chapterStart(chapters, "Chapter Two"), 100);
  assert.equal(chapterStart(chapters, "Interlude"), 0);
  assert.equal(chapterStart(chapters, null), 0);
});

test("the device's dictionary gets a word or two without their punctuation", () => {
  const of = (text: string) => plainLookup({ text, start: 0, end: text.length });
  assert.equal(of("“sepulchral,”"), "sepulchral");
  assert.equal(of("ad\nhoc"), "ad hoc");
  assert.equal(of("far more than three words"), null);
  assert.equal(of("—"), null);
  assert.equal(of("Cartar’s"), "Cartar");
  assert.equal(of("(sepulchral)."), "sepulchral");
  assert.equal(of("Pell (elder)"), "Pell (elder)");
});
