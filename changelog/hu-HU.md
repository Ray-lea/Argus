# Változásnapló

[简体中文](zh-CN.md) · [繁體中文](zh-TW.md) · [English](en-US.md) · [Español](es-ES.md) · [Deutsch](de-DE.md) · [日本語](ja-JP.md) · [한국어](ko-KR.md) · [Français](fr-FR.md) · [Русский](ru-RU.md) · [Türkçe](tr-TR.md) · [Português (Brasil)](pt-BR.md) · [עברית](he-IL.md) · [Українська](uk-UA.md) · [العربية](ar-SA.md) · **Magyar**

Az Argus kiadásainak felhasználók számára látható változásai. A verziók a [szemantikus verziószámozást](https://semver.org/) követik. A fájl a [kínai változásnapló](zh-CN.md) bejegyzésenkénti fordítása.

## [0.8.0](https://github.com/Ray-lea/Argus/compare/v0.7.0...v0.8.0) - 2026-12-07

A v0.8.0 alapértelmezés szerint kikapcsolt AI-hozzáférést vezet be. Engedélyezve a helyi AI-kliensek MCP-n keresztül lekérdezhetik az Argus folyamat-, teljesítmény-, előzmény-, szolgáltatás- és indítási adatait. A csak olvasó hozzáférés segíthet a lassulás, magas erőforrás-használat és melegedés okainak feltárásában. Az alkalmazáson belüli frissítések a telepítők és kiadási megjegyzések eredetét és sértetlenségét Ed25519 mellett posztkvantum ML-DSA-65 aláírással is ellenőrzik. Ebben a kiadásban még az Ed25519 eredménye dönti el a telepítést; a posztkvantum ellenőrzés eredménye a diagnosztikai naplóba kerül. Később mindkét aláírásnak érvényesnek kell lennie, így az Ed25519-et feltörő kvantumszámítógép sem hamisíthatna frissítést pusztán azzal az aláírással.

A kiadás új feladatokhoz választható futtatási azonosságot, több folyamat kijelölését és csoportos műveleteket, indítási ütemezett feladatokat, küszöbértékeket, figyelőkártyákat, tálcaszámformátumokat, egyéni betűtípusokat és koreai felületet is ad. Az adatgyűjtés és felület átdolgozása után a mintavétel ideje körülbelül felére csökkent, és az értesítési területre rejtett főablak dedikált GPU-memóriája is nagyjából feleződött. Emelt jogosultságú szolgáltatásnál vagy 0.5.0-ról és korábbról frissítve előbb olvassa el a frissítési tudnivalókat.

Az AI-hozzáférés beállítását és a lekérdezhető adatokat a [felhasználói útmutató](https://github.com/Ray-lea/Argus/blob/main/docs/guide/settings/ai-access.md) ismerteti (kínaiul). A többi funkció részletei a [dokumentációs oldalon](https://argustask.com/docs/) olvashatók (kínaiul).

### Kompatibilitást érintő változások

- **Emelt jogosultságú szolgáltatás protokollja**: A kommunikációs protokoll 12-ről 13-ra változik. Az Argusnak és a szolgáltatásnak azonos protokollt kell használnia a szolgáltatásadatokhoz és az emelt jogosultságú műveletekhez. A 0.7.0-val vagy korábbival telepített szolgáltatást frissíteni kell; az új szolgáltatás a régi Argus-verziók ilyen kérelmeit már nem kezeli.
- **0.5 előtti adatok**: A beállítások továbbra is olvashatók, két változással: a kizárólag üres értékkel letiltott globális billentyűparancs az alapkombinációval aktiválódik; ha csak a Felületi animációk volt beállítva, az Ablakátmenetek most a Windowst követi. A WebView2-gyorsítótár és a Feladatkezelő-helyettesítés öntesztjének maradványbejegyzései nem törlődnek, használati gondot nem okoznak. Régi programmásolatokra mutató bejelentkezési indítási bejegyzések nem íródnak át automatikusan. Részletek a frissítési tudnivalóknál.

### Új funkciók

- **AI-hozzáférés**: A Beállítások új AI-hozzáférés részén az AI-kliensek engedélyezése alapból ki van kapcsolva. Bekapcsolva az azonos Windows-felhasználó AI-kliensei stdio-kapcsolaton indítják az `argus.exe --mcp` parancsot. Tíz csak olvasó eszköz szolgáltat rendszeráttekintést, folyamatokat, korábbi értékeket és eseményeket, szolgáltatásokat és indítási elemeket. A legutóbbi mintát használja, külön mintavétel nélkül. Nem ad át parancssorokat, ablakcímeket, folyamatfiókokat, hálózati kapcsolatokat, IP- és MAC-címeket vagy hardversorozatszámokat. Az útvonalak felhasználói mappáit környezeti változók vagy helyőrzők, hálózati megosztások kiszolgálóneveit helyőrzők fedik el. Másolja a Kliens beállítása konfigurációját, vagy adja a Beállítás az AI-klienssel utasítását saját konfigurációját szerkeszteni képes kliensnek. ([#233](https://github.com/Ray-lea/Argus/issues/233))
- **Posztkvantum aláírások**: Az x64- és ARM64-telepítők, valamint a kiadási megjegyzések Minisign (Ed25519) mellett ML-DSA-65 (FIPS 204) aláírást kapnak. Az aláírás a fájltípust (adott architektúrájú telepítő vagy kiadási megjegyzések), verziót és SHA-512 lenyomatot fedi le, így más verzióhoz, architektúrához vagy fájltípushoz nem használható fel. A frissítő most ellenőrzi és naplózza az eredményt; hiányzó vagy hibás posztkvantum aláírás még nem akadályozza a frissítést.
- **Új feladat futtatása**: A Futtatás mint listában Jelenlegi felhasználó (általános), Jelenlegi felhasználó (rendszergazda), Másik felhasználó…, SYSTEM és TrustedInstaller választható; Minden jogosultság engedélyezése jelölőnégyzet is elérhető. SYSTEM, TrustedInstaller vagy minden jogosultság esetén a Futtatás után figyelmeztető megerősítés szükséges. A dokumentumok és hivatkozások a választott azonosság fájltársításaival nyílnak meg, hiba esetén indoklással. Általános jogosultságú Argusban a Másik felhasználó is megnyithat dokumentumokat és hivatkozásokat. ([#207](https://github.com/Ray-lea/Argus/issues/207))
- **Többszörös kijelölés és csoportos műveletek**: Ctrl+kattintással egyes elemek adhatók a kijelöléshez vagy vehetők ki, Shift+kattintással vagy Shift+nyíllal tartomány jelölhető ki, Ctrl+A-val a jelenlegi lista összes eleme. A helyi menüben befejezés, felfüggesztés, folytatás, prioritás, I/O- és memóriaprioritás, hatékonysági mód és sormásolás érhető el. A részletek panel a kijelölt folyamatok számát és összesített erőforrás-használatát mutatja. ([#90](https://github.com/Ray-lea/Argus/issues/90))
- **Ablakműveletek és folyamatkeresés**: A tálcaablakkal rendelkező előtérbeli folyamat helyi menüjében az Ablak almenü előtérbe hozást, visszaállítást, kis és teljes méretet, valamint bezárást kínál. Az Ablak folyamatának keresése gombot lenyomva a célablakra húzva, majd felengedve kijelölhető a folyamata a Folyamatok oldalon. ([#110](https://github.com/Ray-lea/Argus/issues/110))
- **Ütemezett feladatok az indítási alkalmazásoknál**: Megjelennek a nem rendszerhez tartozó, bejelentkezéskor vagy rendszerindításkor programot futtató feladatok. A Hely fejléc szűr beállításjegyzék, Indítópult, alkalmazáscsomag és ütemezett feladat szerint. A jelenlegi felhasználó saját általános jogosultságú bejelentkezési feladatait közvetlenül engedélyezheti, letilthatja vagy törölheti. A legmagasabb jogosultságú, más fiókhoz, minden felhasználóhoz vagy SYSTEM-hez tartozó feladatokhoz rendszergazdai Argus szükséges. ([#132](https://github.com/Ray-lea/Argus/issues/132))
- **Küszöbértékek**: Az Összetevők → Küszöbértékek alatt CPU- és GPU-használathoz és -hőmérséklethez, memória- és GPU-memória-használati százalékhoz, lemezaktivitáshoz és -hőmérséklethez, akkumulátortöltöttséghez, hálózati fogadáshoz és küldéshez állíthatók be küszöbök. A Magas borostyán, a Kritikus piros. A Kivárás azonnali, 3, 5 vagy 10 másodperces lehet. Az asztali és tálcafigyelő közösen használja, a Trend, Arány és Szám értesítési ikon a CPU-küszöböket követi.
- **Értékkártyák**: A figyelők CPU-, memória-, GPU-, lemez- vagy hálózati értéke fölött eszközadatok és az utolsó 60 minta diagramja jelenik meg. A tálcán azonos eszköz szomszédos értékei közös kártyát használnak. A kártya az öt legaktívabb alkalmazást sorolja; GPU-nál csak az adott GPU motorjait, lemeznél és hálózatnál az összes eszköz alkalmazásonkénti forgalmát számolja. Kattintás megkeresi a folyamatot, jobb kattintás fájlhelyet nyit vagy befejez. Alul a Teljesítmény és Előzmények nyitható meg.
- **Tálcafigyelő megjelenése**: Az Összetevők → Tálcafigyelő alatt betűméret és átlátszatlanság állítható. Vízszintes tálcán a feliratok egy vagy két sorosak lehetnek. Az Érték színe egyszínű vagy színes lehet. ([@hansugao](https://github.com/hansugao) [#195](https://github.com/Ray-lea/Argus/pull/195), [#170](https://github.com/Ray-lea/Argus/issues/170))
- **Tálcaszámformátum**: Választható Szokásos (alapérték), Tömör vagy Kiegyenlített. A Beállítások megjelenítése alatt külön állítható a sebességjelölés, legkisebb egység, tizedesjegyek, százalékjel és simítás.
- **Tálcaértékek neve és sorrendje**: A Megjelenített értékek alatt legfeljebb 12 karakteres név adható. Az olvasás/írás és fogadás/küldés sorrendje egy és két sorban is felcserélhető. Szűk helyen csak teljes értékek látszanak, a +N a többit jelzi; rámutatva megtekinthetők. ([#174](https://github.com/Ray-lea/Argus/issues/174))
- **Animált Futó ikon**: Az Összetevők → Értesítési terület új Futó stílusa macskát mutat, amelynek futási sebességét a CPU-, színét a memóriahasználat határozza meg. ([@hansugao](https://github.com/hansugao) [#196](https://github.com/Ray-lea/Argus/pull/196), [#170](https://github.com/Ray-lea/Argus/issues/170))
- **Betűtípusok**: A Beállítások → Nyelv és megjelenés alatt a felület és az elérési utakhoz, parancssorokhoz, hálózati címekhez és portokhoz használt rögzített szélességű betűtípus is választható. A tálcafigyelő külön betűtípust kapott az Összetevők oldalon. ([#242](https://github.com/Ray-lea/Argus/issues/242))
- **Megjelenítő GPU**: A Beállítások → Animációk új Megjelenítő GPU beállítása alapból Automatikus. Hibrid grafikus gépen kiválasztható a hardveres gyorsítás GPU-ja. Hibernálás vagy kijelzőcsatlakoztatás után is ezt részesíti előnyben, hiányában elérhető másik GPU-ra vált. A lista újranyitva frissíti a csatlakozott eszközöket és jelzi az eltávolított kiválasztott GPU-t. ([#201](https://github.com/Ray-lea/Argus/issues/201))
- **Kis ablakok**: Az ügyfélterület 309 × 312 logikai képpontig zsugorítható, keskeny Windows-illesztési oszlophoz is. Szűk helyen a navigáció keskenyedik vagy felülre kerül. A Teljesítmény Eszközváltás parancsa kiválasztja az összecsukott eszközt; a Folyamatok egyes eszköztárgombjai a További műveletek alá kerülnek, ha kevés a magasság. ([@shteudguy](https://github.com/shteudguy) [#225](https://github.com/Ray-lea/Argus/pull/225))
- **Első indítási útmutató**: Az első lépés témaválasztást is kínál. Az Értesítési terület és figyelők lépés ikonstílust és figyelőkapcsolókat, a frissítési lépés újverzió-értesítési kapcsolót ad. A végén gyakori műveletek, például a Ctrl+1–9 oldalváltás láthatók.
- **Koreai nyelv**: A felület, telepítő és változásnapló koreaiul is elérhető. ([@jinhyeok694](https://github.com/jinhyeok694) [#181](https://github.com/Ray-lea/Argus/pull/181), [#117](https://github.com/Ray-lea/Argus/issues/117))
- **Hálózati címek másolása**: A Teljesítmény oldalon minden IPv4-, IPv6- és fizikai címhez másolásgomb tartozik, a kibontott listában is. ([#208](https://github.com/Ray-lea/Argus/issues/208))
- **Emelt jogosultságú szolgáltatás állapota**: Ha kernelszintű adatolvasás közben a Windows szolgáltatáskezelője váratlan szolgáltatásleállást jelez, az Argus munkamenetenként egyszer értesít. A Megtekintés a szolgáltatás beállításkártyáját nyitja. Az Előzmények sáv jelzi a kikapcsolt vagy elérhetetlen érzékelőket, ha az időszakban nincs például CPU-magfeszültség, és a Beállításokhoz vezet.

### Teljesítmény

- **Mintavétel és adatfrissítés**: A folyamatlekérdezések és hardvermintavétel párhuzamosak, a felület közvetlenül olvassa az eredményt. Kiadási buildekkel, körülbelül 610 folyamat mellett a medián mintavételi idő 27,3 ms-ról 12,4 ms-ra, a Folyamatok és Teljesítmény privát lefoglalt memóriája körülbelül 10–14%-kal csökkent.
- **Listagörgetés és előzménydiagramok**: 165 Hz-es kijelzőn a képkockánkénti rajzolási idő gyors szolgáltatásgörgetésnél körülbelül 38%-kal, előzményeltolásnál és a történeti folyamatlista görgetésénél 34%-kal csökkent. A diagram fölötti mutatómozgás és a folyamatrészletek görgetése is kevesebb GPU-időt igényel.
- **Diagramanimációk és szoftveres megjelenítés**: Kiegyensúlyozott vagy Energiatakarékos animációnál az ablak ritkábban ébred, ha nincs mit újrarajzolni. Hardveres gyorsítás nélkül az előzményeltolás és a történeti folyamatlista görgetése képkockánként körülbelül 73%-kal kevesebb CPU-ciklust igényel.
- **Háttérhasználat**: Értesítési területre rejtett főablakkal a dedikált GPU-memória körülbelül 90–99 MiB-ról 47–48 MiB-ra, a privát lefoglalt memória 15–27%-kal csökkent. Sok folyamat együttes kilépése után a mintavétel használaton kívüli memóriája felszabadul.
- **GPU- és rezidens memória**: Az egyszínű, nagy felbontású áttekintő és 4K-ablakos diagramok kevesebb GPU-memóriát igényelnek. 1720 × 1063 ügyfélterületen frissítve a Folyamatok körülbelül 6 MiB, a CPU többmagos nézete 13 MiB dedikált GPU-memóriát takarít meg. Csak az aktív nyelv szövege töltődik be. Az NVIDIA-érzékelők olvasása körülbelül 20 MiB-tal kevesebb rezidens memóriát hagy használatban (RTX 4060 Laptop mérés).
- **Folyamatmegfigyelés**: 131 072 rekordos megfigyelésfájl megnyitásakor az adatok heapmemóriája körülbelül 29 MiB-ról 17 MiB-ra csökkent.
- **Listagörgetés nagy méretezéssel**: 150%-os effektív méretezésnél, 62 hosszú parancsot mutató Indítási alkalmazások oldalon a kiadási build 29–30-ról 100 fps-re gyorsult. A felületi szál másodpercenkénti CPU-ideje 57–58%-kal csökkent, a legaktívabb GPU-motor használata körülbelül 1,0%-ról 1,6%-ra nőtt.

### Javítások

- **CPU-hőmérséklet és frekvenciakorlátok**: Az Argus nem kérdez le ACPI-hőzónákat, amelyek egyes laptopok firmware-ét frekvenciakorlátozásra késztethették. A CPU-hőmérséklet belső érzékelőből származik, elsősorban csomaghőmérsékletből, ennek hiányában a legmelegebb magból. ([#218](https://github.com/Ray-lea/Argus/issues/218), [#226](https://github.com/Ray-lea/Argus/issues/226))
- **Indítás és frissítés**: A több másodperces Windows energia- vagy processzorszámláló-olvasás háttérben fut, így nem akadályozza az indítást és frissítést. Az indítás után elérhetővé váló energiaszámlálók CPU-fogyasztási értékei újraindítás nélkül megjelennek. Ha egy GPU nem tud megjelenítőt inicializálni, az Argus másik GPU-val vagy szoftveres megjelenítéssel próbálkozik. ([#246](https://github.com/Ray-lea/Argus/issues/246), [#253](https://github.com/Ray-lea/Argus/issues/253), [#266](https://github.com/Ray-lea/Argus/issues/266))
- **Feladatkezelő helyettesítése**: Összeomlás után korlátozott jogosultsággal újraindult Intézőből is megnyílik az Argus, és újra engedélyezhető a helyettesítés. Windows 10-en az általános jogosultságú rendszer-Feladatkezelő megnyitásakor szükség szerint emelést kér. Az indító rövid biztonságiszoftver-zárolásánál legfeljebb 10 másodpercig újrapróbálkozik. ([#257](https://github.com/Ray-lea/Argus/issues/257), [#253](https://github.com/Ray-lea/Argus/issues/253))
- **Emelt jogosultságú szolgáltatás és biztonsági szoftver**: Indítás megtagadásakor legfeljebb 30 másodpercig újrapróbálkozik, majd a szolgáltatásmappa megbízható listához adását javasolja. A rendszergazdai indító és engedélyezési adat írásakor kivárja a rövid fájlzárakat. Védett mappa ellenőrzési hibájánál megnevezi a mappát és okot. ([#217](https://github.com/Ray-lea/Argus/issues/217))
- **Szolgáltatáskarbantartás**: Más program által átvett Feladatkezelő-indítási pont mellett is frissíthető vagy javítható az emelt jogosultságú szolgáltatás, az indítási pont és helyreállítási fájlok megőrzésével. Régebbi protokoll észlelése után nem ismétli a szolgáltatásellenőrzést minden érzékelő-, lemez- vagy hálózati olvasáskor. Az alacsony integritású kapcsolatok mellett maradnak szabad kéréshelyek az érzékelőknek és szolgáltatásműveleteknek.
- **Szolgáltatás eltávolítása**: Visszaállított Feladatkezelőnél, ha más program nem vette át a pontot, a szolgáltatás eltávolítása törli a helyettesítés indítóját, helyreállítóját és adatát is az `Argus Privileged` mappából. A megerősítés jelzi, hogy a Windows Feladatkezelő áll vissza, vagy más program beállítása marad meg.
- **Telepítés**: Javítva a GetWindowSubclass hiánya miatti „belépési pont nem található” hiba egyes gépek telepítése és frissítése során. Védett mappába újratelepítéskor megszakadt másolás után a régi futtatható fájl használható marad. Takarításkor megmaradnak a célfájlok, ha az írható mappa csomóponttá változik. Ha a régi mappa nem mozgatható félre és fájljai sem törölhetők, a telepítő újrapróbálkozást kínál. Foglalt fájlnál zárja be a használó programot és próbálja újra, vagy szakítsa meg a frissítést az eredeti program és eltávolító megőrzéséhez.
- **Alkalmazáson belüli frissítés**: Csak HTTPS-átirányítás fogadható el. A közvetlen GitHub-letöltés csak GitHubról kér telepítőt, legfeljebb 512 MiB méretben. A stabil csatorna kizárja a tévesen odairányított előzetes kiadásokat. Visszavont letöltést egyik csatorna sem kínál tovább, akkor sem, ha az utód letöltése sikertelen. Az ellenőrzött telepítőt használja a gyorsítótár-útvonal csomópontjának változásakor is, indítás után eltávolítja az értesítési ikont és bezárja a tálcafigyelőt.
- **AMD Ryzen-érzékelők**: Támogatott a 0x00540104 érzékelőtábla egy-CCD-s Raphael processzorokon, például Ryzen 5 7500F-en. A támogatott Ryzen APU-k és Raphael CPU-áttekintése Hőmérsékletkorlátot mutat. Rövid PCI-foglaltságnál a csomag- és CCD-hőmérséklet külön-külön legfeljebb 3 másodpercig megtartja az utolsó érvényes értéket. Egyes APU-k átmenetileg elutasított olvasását egyszer újrapróbálja. ([#219](https://github.com/Ray-lea/Argus/issues/219), [#234](https://github.com/Ray-lea/Argus/issues/234), [#235](https://github.com/Ray-lea/Argus/issues/235))
- **CPU- és GPU-értékek**: Intel hibrid és mobil processzorokon a Windows alapsebességét részesíti előnyben. Két-GPU-s laptopon a számozás a Feladatkezelőt követi, az érzékelők olvasása a diszkrét GPU ébredésekor azonnal megkísérelhető. Nem csatlakoztatott ventilátor nem mutat 65 535 RPM-et; egyes AMD GPU-k maximális hőmérséklete újra helyes Celsius-érték. Két minta között röviden aktív, majd újra elaludt GPU-nál nem küld ébresztő illesztőprogram-kérést. ([#219](https://github.com/Ray-lea/Argus/issues/219))
- **Több-GPU-s előzmények**: GPU-nként rögzített adatoknál az adott GPU sávjának kártyája az azon mért használat alapján rangsorol. Ha a kiválasztott időszak nem részletezett adatokat is tartalmaz, jelzi, hogy az összes GPU használatát veszi alapul. ([#213](https://github.com/Ray-lea/Argus/issues/213))
- **NVMe-állapotnapló**: A nyers értékek számrendszerváltása után az olvasási/írási parancsszámok és bekapcsolt órák továbbra is decimálisak.
- **Történeti folyamatlista**: A Lemez, Energiafelhasználás és Rögzített idő fejlécekre kattintva rendezhető. A legfrissebb adatok követésekor az új folyamat még hiányzó számlálói üresek. Ha olvasás közben változik az időpont, időszak vagy trend, a legutóbbi választás jelenik meg. Az előzmények dátumai, időpontjai és időtartományai a felület nyelvét követik.
- **Beállítások mentése**: Téma, nyelv vagy billentyűparancs lemezre írása közben a felület reagál. Gyors egymásutáni módosításoknál és mentés közbeni kilépéskor a későbbi értékek megmaradnak. Sikertelen téma- vagy nyelvmentésnél értesítés jelzi, hogy a következő indításkor visszatérhet az előző érték. Sikertelen beállításmigráció után később kiválasztott és mentett előzményidőszak túléli az újraindítást.
- **Zárolt beállításfájl**: Ha más program indításkor zárolja, az Argus alapbeállításokkal fut, és nem írja felül a fájlt. Az előzményrögzítés, billentyűparancsok és frissítéskeresés szünetel, a Beállítások indokolja. A fájlt használó program bezárása és az Argus újraindítása visszaállítja a mentett értékeket.
- **Időpontok a Beállítások és Előzmények oldalakon**: Az Utolsó ellenőrzés és az előzmények kezdődátuma az akkori nyáriidő-eltolást használja, javítva az egyórás eltérést. Óraátállítást átfogó időszaknál a folyamatlista címe és kártyája mindkét végpont UTC-eltolását mutatja.
- **Folyamatműveletek célpontjai**: A művelet előtt az Argus ellenőrzi a folyamat azonosságát nulla létrehozási időnél is, elkerülve az újrafelhasznált PID más folyamatára hatást. Új PID-tulajdonos esetén a régi sor már nem kapja meg az új folyamat útvonalát, leírását vagy ikonját.
- **Folyamatlista**: Rámutatás miatti rendezésszünetnél a helyi menü megtartja a sorrendet. Több Intéző-folyamatnál az asztali rendszerhéj újraindítás után is újraindítható a menüből. Szülőből, Előzményekből vagy fájlhasználati vizsgálatból ugrás a célsorra görget. Szüneteltetett rendezéskor az új folyamat saját alkalmazás- vagy faágában marad. Kategória- vagy felhasználócsoport-váltáskor minden sor a megfelelő fejléc alatt marad. ([#228](https://github.com/Ray-lea/Argus/issues/228), [#248](https://github.com/Ray-lea/Argus/issues/248))
- **Billentyűzetes navigáció üres listában**: A ↑, Page Up és End többé nem omlasztja össze az Argust, ha a keresés vagy szűrő üres listát eredményez.
- **Folyamatnézet és rendezés**: Ismeretlen mentett nézetnévnél az alapértelmezett Alkalmazások nézet nyílik meg. Ismeretlen rendezési oszlopnál CPU szerint rendez, megtartva a mentett növekvő/csökkenő irányt.
- **Ugrás szolgáltatáshoz**: Csak leállított szolgáltatások szűrője mellett futó szolgáltatáshoz ugrás törli a szűrőt és kijelöli a célt. Ha keresés vagy szűrő elrejti a kijelölt szolgáltatást, az indítás, leállítás és újraindítás gombok inaktívak.
- **Indítási alkalmazások**: A Hely szerinti rendezés a megjelenített neveket használja. Tabulátorral elválasztott argumentumoknál és csak PATH-ban keresendő programnévnél is megtalálja a fájlt, elkerülve a téves Hiányzó fájl jelzést.
- **A fájlt használó folyamatok**: Ha az előző lekérdezés vége előtt másik fájlcsoportot húznak be, a párbeszédpanel a második csoport használóit mutatja.
- **Fájl helyének megnyitása**: Alapértelmezett külső fájlkezelőt, például Directory Opust használ; ha az regisztrált ablakot a Windowsban, a célfájlt is kijelöli. ([#210](https://github.com/Ray-lea/Argus/issues/210))
- **StartAllBack klasszikus tálca**: A figyelő csak a gombterület szabad helyét használja, a feladatgombok láthatók maradnak. Bezáráskor visszaadja a helyet. ([@youxiaohou](https://github.com/youxiaohou) [#224](https://github.com/Ray-lea/Argus/pull/224))
- **Figyelők elhelyezése és szövege**: Win+P vetítési módváltás után a kiterjesztett asztal visszaállítása visszaviszi a tálcafigyelőt a kiválasztott kijelzőre. Tört méretezésnél, például 125%-on az asztali listapanel teljes neveket mutat. Kétsoros tálcafeliratoknál helyhiány esetén a beállított sorrend első értékei látszanak. ([#241](https://github.com/Ray-lea/Argus/issues/241))
- **Kerekítés a figyelőkben**: Az egész fokos hőmérsékletek fél foknál nullától távolodva kerekednek, az egész fokos színküszöbökkel egyezően. Az értesítési elemleírás CPU- és memóriaszázalékai is ezt követik.
- **Diagramok és párbeszédpanelek**: Simább világos-sötét diagramátmenetek. A folyamatáttekintő sáv fölötti mutató nem okoz villódzó csíkokat. Párbeszédpanel-váltáskor a háttérfedés fényereje folyamatosan változik.
- **Időszak- és útmutatóelrendezés**: Szűk helyen az Egyéni időszak naptára és eseményei egymás alá kerülnek. Tört méretezésnél a hét dátumai egy sorban maradnak. Nagyított felületen az első indítás gombjai sort törnek és elérhetők maradnak.
- **Diagramfrissítés**: Hardveres gyorsításnál a diagram nem használ időnként régi képet új minta kihagyásával. CPU-magkártyán álló mutatónál a hőmérséklet, frekvencia, kihasználtság és kernelidő mintánként frissül.
- **Legördülő listák**: A billentyűzetes kiemelés követéséhez görgetnek; megnyitáskor a jelenlegi választás látható.
- **Egérgörgős görgetés**: Gyors görgetés közbeni irányváltás az utoljára látott helyről indul vissza. A Windows képernyőnkénti görgetésénél egy fokozat egy oldalt jelent. Ablakos változó frissítési frekvenciánál a statikus oldalak megállás és ugrás nélkül görgethetők. ([#256](https://github.com/Ray-lea/Argus/issues/256), [#269](https://github.com/Ray-lea/Argus/issues/269))
- **Memória és GPU-memória**: Javítva egyes NVIDIA-illesztőprogramok memórianövekedése folyamatos diagramgörgetésnél. Görgetés után az inaktív rétegek, az utolsó párbeszédpanel bezárásakor annak GPU-memóriája gyorsan felszabadul. Eltávolított lemez, adapter vagy akkumulátor előnézeti diagramja is felszabadul, így ismételt eszközváltozás nem halmoz memóriát.
- **Hibaüzenetek**: Sikertelen folyamatbefejezés, prioritásállítás, szolgáltatásművelet vagy kapcsolatbontás jelzi a célt, műveletet és okot. A rendszerhibák a felület nyelvét részesítik előnyben, hexadecimális hibakóddal. A gyakori frissítési, fájl- és választópanel-hibák külön magyarázatot kapnak. Rendszergazdaként vagy szolgáltatáson keresztül megtagadott folyamatműveletnél az üzenet jelzi a lehetséges védelmet.
- **Fordítások**: A hagyományos kínai Előzmények és műveleti üzenetek egységesen nevezik az emelt jogosultságú szolgáltatást. A spanyol folyamat- és szolgáltatásüzenetek következetesen udvarias megszólítást használnak. A két kínai telepítő egységesen kéri a futó Argus bezárását.

### Egyéb

- **Felületi keretrendszer**: GPUI Kit 0.12.0 és GPUI 0.3.15. Más virtuális asztalon az ablakok nem rajzolnak, visszatéréskor a következő képernyőfrissítésre újrarajzolnak. A billentyűzetes táblakijelölés a célsort vagy -oszlopot láthatóvá görgeti. Csak a keretrendszerfrissítést összehasonlítva gyors előzményeltolás és -görgetés CPU-ideje körülbelül 20%-kal csökkent.
- **Függőségek**: A `windows` 0.101.0-ra, a `heapless` 0.9.4-re frissült; utóbbi a RUSTSEC-2026-0574–RUSTSEC-2026-0582 kilenc memóriabiztonsági hibáját javítja. A `serde_json` 1.0.157 a RUSTSEC-2026-0649 és RUSTSEC-2026-0650 hibákat javítja. A frissítések az Argusszal települnek, külön teendő nélkül.

### Frissítési tudnivalók

- **Emelt jogosultságú szolgáltatás**: A telepített kiadás frissítése a meglévő szolgáltatást is próbálja frissíteni. Hordozható kiadásnál vagy telepítőhiba után kattintson a Beállítások → Engedélyek → Emelt jogosultságú szolgáltatás → Szolgáltatás frissítése gombra, és engedélyezze az emelést. Addig a szolgáltatásadatok hiányoznak, a kézi műveletek és szabályok az Argus saját jogosultságával futnak.
- **CPU-hőmérséklet**: Kikapcsolt kernelszintű érzékelőkkel ettől a kiadástól nem gyűjt új CPU-hőmérsékletet, a régi előzmények megmaradnak. Támogatott x64-gépen a Beállítások → Engedélyek → Kernelszintű érzékelők bekapcsolásával folytatható.
- **Frissítés 0.5.0-ról**: A v0.5.0 előzményfájljai nem tekinthetők meg. A frissítés napján folytatott rögzítés az aznapi régi fájlt is felülírja. Megőrzésükhöz frissítés előtt lépjen ki és mentse az előzménymappát. Lásd: [régi verziók frissítése és adatmegőrzés](https://github.com/Ray-lea/Argus/blob/main/docs/guide/settings/updates.md#旧版升级与数据) (kínaiul).
- **Frissítés 0.4.x-ről vagy korábbról**: A kizárólag üres értékkel letiltott globális parancs újra aktív Ctrl+Alt+Esc-ként; a Beállítások → Billentyűparancsok alatt újra letiltható. Ha csak a Felületi animációk volt beállítva, az Ablakátmenetek a Windowst követi; az Animációk alatt újra kiválasztható. Ha az Argus nem indul bejelentkezéskor, az Indítás és értesítési terület alatt kapcsolja ki és be az indítást.
- **Több-GPU-s előzmények régebbi verzióban**: A 0.8.0 olvassa a 0.7.0 előzményeit. Visszaállás után a 0.7.0 az új GPU-nkénti adatokat tartalmazó mintákban vagy összesített időszakokban kihagyja a folyamatlistát; a rendszerértékek elérhetők maradnak.

## [0.7.0](https://github.com/Ray-lea/Argus/compare/v0.6.0...v0.7.0) - 2026-11-27

Az Argus v0.7.0 Windows ARM64 telepítőt és hordozható kiadást hoz, natív alkalmazással, emelt jogosultságú szolgáltatással és Feladatkezelő-helyettesítéssel. A Folyamatok 27 választható oszlopot, Memóriaképfájl létrehozása és Hibakeresés műveletet kap. Új bájtegység-beállítás, függőleges tálcatámogatás és újverzió-értesítés érkezik. Csökken a nyugalmi újrarajzolás; javulnak a Ryzen 9000 érzékelői, a Start gombot takaró tálcafigyelő és a regisztrációja törlése után újra nem telepíthető szolgáltatás.

A dokumentációs oldal teljesen megújult; a funkciók használata a [dokumentációs oldalon](https://argustask.com/docs/) olvasható (kínaiul).

### Kompatibilitást érintő változások

- **Oszlopmenü**: A Folyamatok fejlécmenüjében megszűnik a kategóriánkénti oszlopkapcsolás. Az Oszlopok kiválasztása… párbeszédpanelben választhatók ki a megjelenítendő oszlopok.

### Új funkciók

- **Windows ARM64**: Natív ARM64 telepítő és hordozható kiadás érhető el az alkalmazáshoz, szolgáltatáshoz, rendszergazdai módhoz és Feladatkezelő-helyettesítéshez. A frissítő ARM64-en marad. A Teljesítmény mutatja az ARM64 processzor gyártóját, modelljét, utasításkészleteit és virtualizálási állapotát; a CPU-fogyasztás Windows-energiamérőből származik. Kernelszintű érzékelők ARM64-en még nincsenek. ([#172](https://github.com/Ray-lea/Argus/issues/172))
- **Folyamatoszlopok**: 27 választható oszlop, köztük futási idő, kernel- és felhasználói CPU, környezetváltások, megosztott munkakészlet, lapozható/nem lapozható készlet, súlyos laphibák, lemez- és I/O-műveletek és összesítéseik. Ha egyik sincs kiválasztva, a mintavétel költsége változatlan.
- **Részletek panel**: Minden választható folyamatoszlop értékét megjeleníti. Az Erőforrások és Összesített értékek környezetváltásokat, súlyos laphibákat és másodpercenkénti kérelmeket is mutatnak; a munkakészlet és lefoglalás csúcsai is láthatók. A Részletek másolása ezeket is tartalmazza.
- **Memóriaképek és hibakeresés**: Egy folyamat helyi menüje Memóriaképfájl létrehozása és Hibakeresés műveletet kapott. A memóriakép ideiglenes mappába kerül, készültekor az értesítés mutatja az útvonalát. Regisztrált JIT-hibakereső esetén a Hibakeresés elindítja és a folyamathoz csatolja azt. ([#169](https://github.com/Ray-lea/Argus/issues/169), [#197](https://github.com/Ray-lea/Argus/issues/197))
- **Bájtegységek**: A Beállítások → Adatok és előzmények alatt Hagyományos (alapérték), Bináris IEC és Decimális SI választható. A memória, tárkapacitás, átviteli sebességek, diagramtengelyek és figyelők együtt váltanak. ([#156](https://github.com/Ray-lea/Argus/issues/156))
- **Függőleges tálca**: Bal vagy jobb oldali tálcán a figyelő függőlegesen rendezi az értékeket. Mind a négy stílus támogatott, és csak az elférő értékek jelennek meg. ([#177](https://github.com/Ray-lea/Argus/issues/177))
- **Újverzió-értesítések**: Rejtett vagy háttérben lévő ablaknál a telepített verzió a letöltött és ellenőrzött új kiadásról, a hordozható a megtalált új kiadásról küld Windows-értesítést. Kattintva a frissítési panel nyílik meg. A Beállítások → Frissítések értesítési kapcsolója kikapcsolva csak az ablak jobb alsó sarkában jelez.
- **Oldalváltás**: Ctrl+Tab és Ctrl+Shift+Tab a következő vagy előző oldalra vált, a végeknél körbefordulva. ([#185](https://github.com/Ray-lea/Argus/issues/185))
- **Felső navigáció**: Helyhiánynál előbb ikonokra csukódnak az oldallapok, rámutatva névvel és billentyűparanccsal. Az oldalvezérlők csak további helyhiánynál kerülnek új sorba. ([#87](https://github.com/Ray-lea/Argus/issues/87))
- **Dokumentációs oldal**: Teljesen újraírt dokumentáció. Az Első lépések gyorsindítást, bemutatást, telepítést/frissítést és Windows Feladatkezelő-összehasonlítást tartalmaz. Az útmutató alkalmazásoldalakra bontva ismerteti a Folyamatokat, Teljesítményt, Szolgáltatásokat és indítási alkalmazásokat, Kapcsolatokat, Előzményeket és más funkciókat, a kóddal összevetve.

### Teljesítmény

- **Újrarajzolás**: Változatlan tartalmú látható ablakok már nem rajzolódnak újra minden képernyőfrissítéskor. 160 Hz-es kijelzőn a nyugalmi Beállítások másodpercenkénti CPU-ciklusa körülbelül feleződik; az animáció és görgetés képkockasebessége változatlan.

### Javítások

- **Értesítési ikon**: Az alapstílus Alkalmazásikon lett, mert a Trend sötét tálcán nehezen látszott. Az Összetevők legördülő listából választ stílust. ([#178](https://github.com/Ray-lea/Argus/issues/178))
- **Tálcafigyelő**: Középre igazított gomboknál nem takarja a Startot és alkalmazásgombokat, csak az elférő értékeket mutatja. Házirenddel letiltott widgeteknél nem hagy üres helyet a Widgetek gombnak.
- **Asztali figyelő**: Windows- vagy Argus-indítás után az engedélyezett figyelő azonnal megjelenik, ki-be kapcsolás nélkül.
- **Ryzen 9000**: Letiltott CCD-magokkal rendelkező modellek, például Ryzen 9 9900X3D már nem mutatnak ismeretlen érzékelőtáblát, és olvassák a PPT/TDC értékeket és korlátokat. Ellenőrzött magleképezés után magonkénti hőmérséklet, feszültség és C0/C1/CC6-időarány is megjelenik. ([#203](https://github.com/Ray-lea/Argus/issues/203))
- **GPU- és CPU-értékek**: Alvó diszkrét GPU-nál megmarad az utolsó maximális magórajel. Bekapcsolt kernelszintű érzékelőkkel és 30 másodperces háttéridőközzel nem tűnik el időnként a CPU-fogyasztás és effektív órajel, az előzményekből sem hiányoznak.
- **Szolgáltatás és kernelszintű érzékelők**: Biztonsági szoftver vagy takarító által törölt szolgáltatásregisztráció után Windows-újraindítás nélkül újratelepíthető. Eltávolított PawnIO vagy eszköz után az érzékelők bekapcsolása automatikusan újratelepíti az illesztőprogramot, ha a telepített verzió 2.2.0 vagy korábbi.
- **Rendszergazdai mód**: Megmaradt azonos nevű ütemezett feladat mellett is bekapcsolható. Elutasított regisztrációnál lehetséges biztonságiszoftver-blokkolást jelez, például 360-at. A hibakódok egyszer jelennek meg, a HRESULT-ok hexadecimálisan.
- **Feladatkezelő helyettesítése**: Rendszergazdai fióknál a Windows Feladatkezelő egyszeri megnyitása már működik. Nem válaszoló Argusnál a tartalék Windows Feladatkezelő felesleges további várakozás nélkül indul.
- **Jobbról balra írt szöveg**: A folyamatnevek, leírások és keresőmező arab, héber és más jobbról balra írt szövege nem jelenik meg fordítva. ([#155](https://github.com/Ray-lea/Argus/issues/155))
- **Menük és panelek**: Az ablak alján nyitott hosszú almenük utolsó eleme nem vágódik le. A részletek címkeoszlopa a leghosszabb felirathoz igazodik, így például a Dedikált GPU-memória nem törik sorba. Mica-ablakban bezáráskor nem villannak fehéren a párbeszédkártyák.
- **Ikonok frissítés után**: Telepítés és frissítés után az asztali és tálcára rögzített parancsikonok újraindítás nélkül az új ikont mutatják.

### Frissítési tudnivalók

- **Emelt jogosultságú szolgáltatás**: A protokoll marad 12. A Ryzen 9000, a háttérbeli kernelszintű fogyasztás, a Feladatkezelő-javítások és Windows 11 24H2 előtti általános jogosultságú lemezművelet-számlálók a szolgáltatás frissítése után működnek. A telepített kiadás frissítése frissíti a szolgáltatást; hordozhatónál használja a Beállítások → Engedélyek → Emelt jogosultságú szolgáltatás → Szolgáltatás frissítése parancsot.
- **Telepített verzió ARM64-gépen**: A 0.6.0 még x64-telepítőt tölt le, amely ARM64-verziót kér és kilép. Töltse le az `Argus_0.7.0_arm64-setup.exe` fájlt a weboldalról, és telepítse a meglévő helyre. A beállítások és előzmények megmaradnak, a későbbi frissítések ARM64-esek.
- **Hordozható verzió ARM64-gépen**: Kilépés után cserélje a programot az `Argus_0.7.0_arm64.exe` fájlra. Bekapcsolt rendszergazdai futtatást előbb kapcsoljon ki, majd fájlcsere után az új verzióban ismét be.
- **Értesítési ikon**: Korábban nem módosított stílusnál frissítés után az alkalmazásikon látható. Élő CPU-hoz az Összetevők Értesítési ikon beállításában Trend, Arány vagy Szám választható.

## [0.6.0](https://github.com/Ray-lea/Argus/compare/v0.5.0...v0.6.0) - 2026-11-23

Az Argus v0.6.0 pontmátrixos teljesítménydiagram-ikont és új főablakot hoz egyszerűbb címsorral, átszervezett oldal- és állapotsávval, Mindig felül gombbal. Az új Összetevők oldal élő értékeket mutathat az értesítési területen, asztalon és tálcán; az Előzmények többsávos diagramokat, erőforrás-eseményeket és indításokon átívelő folyamatmegfigyelést kap. Új a szivárgásjelzés, energiahasználati oszlopok, cellamásolás és CSV-export a négy listaoldalon, szolgáltatás- és indításielem-törlés, NPU-figyelés, érintés és hardveresgyorsítás-kapcsoló. Csökken a görgetés és újrarajzolás költsége; javul az Intel RST VMD lemezrészleteinek kékhalála, és az Argus nem ébreszt kikapcsolt diszkrét GPU-t vagy leállt merevlemezt.

### Kompatibilitást érintő változások

- **Előzmények**: Új tárolási formátum miatt csak a 0.6.0-tól rögzített adatok láthatók. Az első írás felülírja az aznapi régi formátumú fájlt; régi Argus nem olvassa az új adatokat.
- **Szolgáltatásprotokoll**: A protokoll 11-ről 12-re változik. Folyamatbefejezés vagy I/O- és memóriaprioritás-módosítás előtt frissítse a meglévő szolgáltatást.

### Új funkciók

- **Alkalmazásikon**: Méretenként külön elrendezett pontmátrixos diagramikon, amely a tálcán, címsorban és frissített parancsikonokon éles marad. A Névjegy és útmutató pontokból formál logót, majd az utolsó tíz CPU-minta élő pontdiagramjává alakul. Kikapcsolt Felületi animációknál azonnal a diagram jelenik meg.
- **Címsor**: Logó, szélességhez igazodó kereső és szabványos Windows-ablakgombok; minden maradék üres terület húzható. Az új kitűzőgomb a Mindig felül állapotát újraindításon át megőrzi. ([#121](https://github.com/Ray-lea/Argus/issues/121))
- **Oldal- és állapotsáv**: Az oldalvezérlők és További műveletek a navigáció mellé kerülnek, a folyamatnézetek ikonosak. A menü új feladatot (Ctrl+N), fájlhasználati keresést, billentyűparancsokat, Szolgáltatásoknál rendszerkonzolt gyűjt össze. Az állapotsáv szüneteltetést, időközt ad, a verzió frissítési haladást és telepítési panelt mutat. ([#87](https://github.com/Ray-lea/Argus/issues/87))
- **Összetevők oldal**: Értesítési és háttérbeállítások, alapból kikapcsolt asztali és tálcafigyelő. Figyelőből vagy értesítési ikonból nyitva a megfelelő részt jelöli ki.
- **Élő értesítési ikon**: Alapból Trend CPU-használattal, választható Arány, Szám és Alkalmazásikon. A három élő stílus 80%-nál borostyánra vált. Rámutatva élő kártya, jobb kattintásra az első három CPU-folyamatot és gyakori műveleteket mutató gyorspanel nyílik.
- **Értesítési kártya és gyorspanel**: A kártya a nyelvhez és betűmérethez igazodik, kikapcsolva rendszer-elemleírás használható. A gyorspanel értékeire kattintva a megfelelő Teljesítmény-eszköz nyílik; a rejtett ikonok területéről nyitva az a terület kibontva marad. ([@digital-bombyx](https://github.com/digital-bombyx) [#113](https://github.com/Ray-lea/Argus/pull/113) [#153](https://github.com/Ray-lea/Argus/pull/153))
- **Asztali figyelő**: Élő értékek tartós kis ablakban, Sáv vagy Panel elrendezéssel; panelben Lista, Görbék és Mérők stílussal. Húzása a kijelző munkaterületén marad; mindig felül, helyzetrögzítés, átkattinthatóság és átlátszatlanság állítható.
- **Tálcafigyelő**: Élő értékek Feliratok, Görbék, Kapszulák vagy Nagy számok stílussal. Az Összetevők és jobb kattintásos panel előnézetet és azonnali stílusváltást ad; a panel kijelzőt, értékeket és húzásos sorrendet is állít. ([#28](https://github.com/Ray-lea/Argus/issues/28), [#123](https://github.com/Ray-lea/Argus/issues/123))
- **Több kijelző és ablakváltás**: Leválasztott kijelzőről a tálcafigyelő az elsődlegesre költözik, visszacsatlakozáskor visszatér. Kattintás az ikonon vagy tálcafigyelőn elrejti a takaratlan főablakot, vagy előre hozza a rejtett, kis méretű vagy takart ablakot. Az asztali figyelő dupla kattintással nyitja a főablakot.
- **Figyelőértékek**: Mindkét figyelő 18 értéket kínál, hőmérsékletet, órajelet, fogyasztást és ventilátorsebességet is. GPU-nként, lemezenként és adapterenként választhatók, kategóriák és értékek húzással rendezhetők. A tálca eszközszínű feliratokat használ, azonos CPU/GPU további értékeit mérőszámnévvel jelöli.
- **Figyelők frissítése**: Látható asztali vagy tálcafigyelő mellett a főablak időköze érvényes. Eltérő háttéridőköznél a Beállítások a tényleges ütemet jelzi, a két figyelő bezárása után használt választást megtartva.
- **Előzmények oldal**: Többsávos lépcsős diagram, sávonként második érték rávetítésével. Név és eszköz szerinti keresés, húzásos sávrendezés és átméretezés, a magasságot meghaladó sávok belül görgethetők.
- **Előzménydiagram navigációja**: A görgő a mutató időpontja körül nagyít; nagyítás, görbekattintás vagy kijelöléshúzás megállítja az élő követést. A Vissza a legfrissebbhez, jobb kattintás vagy End folytatja. Sávozás jelöli az adathiányt, az utolsó tíz perc tényleges mintaközöket mutat. ([#79](https://github.com/Ray-lea/Argus/issues/79), [#129](https://github.com/Ray-lea/Argus/issues/129))
- **Élő előzménydiagramok**: A lépcsős görbék folyamatosan haladnak, az alattuk elmozduló görbéhez a rámutatott sáv kurzora valós időben frissül. Az időszak és tengely folyamatos animációval és halványítással vált, a korábban látott hosszú időszak gyorsabban nyílik.
- **Időszakok és események**: A listában 5 perc, 3 óra, 1 nap, 3 nap és Egyéni… választható. Az Egyéni időszak naptárból vagy pontos kezdő- és végidővel adható meg. A 30 napos áttekintés és események óránkénti hőtérképet, magas CPU-t, memóriahiányt és rögzítési hézagokat mutat.
- **Előzmények folyamatlistája**: Keresés a kijelölt pillanatban vagy időszakban, név szerinti rendezéssel alkalmazás-, háttér- és Windows-csoportok. Kibontva a négy legaktívabb példány és a többi összege látható; a helyi menü görbét vetít a diagramra, vagy nevet és PID-ket másol.
- **Előzménykártyák**: CPU- és más folyamatérték-sávon az öt legaktívabb folyamat, folyamatszámsávon az öt legtöbb példánnyal rendelkező program és a többi összege látszik. Hőmérséklet, töltöttség és egyéb csak eszközértékek kizárólag eszközadatokat mutatnak.
- **Rögzített előzmények**: CPU-órajel, fogyasztás, hőmérséklet, memóriarészletek, akkumulátor és eszközönkénti lemez-, GPU- és adapteradatok. A Beállítások → Adatok és előzmények alatt kategóriák és mintánként kb. 20, 40 vagy minden aktív folyamat választható, napi tárhelybecsléssel.
- **Előzménytárolás**: Független idő- és méretkorlát, az előbb elért érvényes; alapból 30 nap és 2 GB. Hét nap után percenkénti átlag, csúcs és legaktívabb folyamat marad. Helyváltáskor az előzmények és megfigyelések áthelyezhetők; más fájlokat tartalmazó célban Argus History almappába kerülnek.
- **Folyamatmegfigyelés**: A helyi menü vagy részletek Folyamat megfigyelése parancsa indításonként 14 értéket rögzít azonos útvonalú programokhoz (memória, CPU, GPU, lemez, I/O, hálózat, szálak, leírók), útvonal nélkül csak a példányhoz. Megnyitja az Előzmények Folyamatmegfigyelés részét indításváltással és többsávos összehasonlítással. ([@hayxe1](https://github.com/hayxe1) [#82](https://github.com/Ray-lea/Argus/pull/82))
- **Megfigyelési adatok**: Tíz percig egyedi minták látszanak, a régebbiek lemezről olvashatók. Legfeljebb hét napig maradnak meg, tárhelykorlátnál a legrégebbiek törlődnek. A leállítás megtartja az adatot; Argus-újraindítás után újra kell indítani a megfigyelést.
- **Folyamatcsoportok**: Külön színű Alkalmazások, Háttérfolyamatok, Windows-folyamatok és felhasználócsoportok. Görgetéskor az aktív fejléc felül rögzített; görgetősávjelölők mutatják a csoporthelyeket és nevet. Rendszerfolyamat-elrejtéskor a rejtettek száma is látható. ([#88](https://github.com/Ray-lea/Argus/issues/88))
- **Folyamatok energiahasználata**: Alapból rejtett Energiafelhasználás és Energiafelhasználási trend oszlopok CPU-, GPU- és lemezaktivitásból becsülnek jelenlegi, illetve körülbelül kétperces átlagos szintet. ([#134](https://github.com/Ray-lea/Argus/issues/134))
- **Folyamatprioritások**: I/O- és memóriaprioritás állítható a menüből, részletekben és választható oszlopokban látható. Az Alapprioritás osztályneveket mutat, a különleges számokat megtartja, numerikusan rendez. ([@digital-bombyx](https://github.com/digital-bombyx) [#80](https://github.com/Ray-lea/Argus/pull/80) [#116](https://github.com/Ray-lea/Argus/pull/116))
- **Rendezés szüneteltetése rámutatáskor**: Szünetnél a rendezési fejléc szünetikont, az állapotsáv Rendezés szünetel jelzést mutat. A Nyelv és megjelenés új kapcsolója alapból be van kapcsolva. ([#86](https://github.com/Ray-lea/Argus/issues/86))
- **Erőforrásszivárgás-jelzések**: Leírószivárgás, halmozódó gyermekfolyamatok és hátramaradt folyamatok automatikus felismerése, borostyán fejlécjelzéssel a célhoz ugráshoz. A részletek bizonyítékot, trendet és javaslatot mutatnak, kilépés után a következő mintánál frissülnek. Programonként figyelmen kívül hagyható, visszaállítható vagy kikapcsolható a Nyelv és megjelenés szivárgásbeállításában.
- **Táblázatadatok másolása**: A Folyamatok, Szolgáltatások, Indítási alkalmazások és Kapcsolatok helyi menüből cellát, nevet és részleteket másolnak. Folyamatoknál Ctrl+C nevet, Ctrl+Shift+C részleteket; kijelölt szövegnél a Ctrl+C előbb azt másolja. ([@digital-bombyx](https://github.com/digital-bombyx) [#161](https://github.com/Ray-lea/Argus/pull/161), [#91](https://github.com/Ray-lea/Argus/issues/91), [#150](https://github.com/Ray-lea/Argus/issues/150))
- **CSV-export**: A négy listaoldal További műveletek → Jelenlegi oldal exportálása CSV-ként… parancsa a képernyőn kívüli sorokat is exportálja, megőrizve az oszlopsorrendet, szűrést, rendezést, egységeket és kibontott csoportokat. ([#139](https://github.com/Ray-lea/Argus/issues/139))
- **Részletek panel**: Erőforrások között csúcs-munkakészlet, virtuális címtér, I/O-sebesség és energiahasználat; az új Összesített értékek között felhasználói és kernel CPU-idő, I/O-bájtok és laphibák. A jobb felső másolásgomb minden kitöltött mezőt szakaszonként másol.
- **Kapcsolatok**: Összecsukható alkalmazáscsoportok, kereséskor a találatok automatikus kibontásával. A Szolgáltatások és Kapcsolatok állapotszűrője az Állapot fejlécbe kerül; a Kapcsolatok TCP, TCPv6, UDP és UDPv6 szűrőt is kap, az állapotszűrővel kombinálva. ([@digital-bombyx](https://github.com/digital-bombyx) [#152](https://github.com/Ray-lea/Argus/pull/152))
- **Szolgáltatások és indítási alkalmazások törlése**: A helyi menü Törlés parancsa megerősítés után eltávolít. Használt szolgáltatást a Windows leállás és felszabadulás után töröl; Indítópult-elemek Lomtárba kerülnek, alkalmazáscsomag-feladatok csak letilthatók. ([#114](https://github.com/Ray-lea/Argus/issues/114), [#146](https://github.com/Ray-lea/Argus/issues/146))
- **Csomagolt alkalmazások szolgáltatásai**: Megtagadott indításitípus-váltásnál megerősítés után a beállításjegyzékbe írható, újraindításig függő jelöléssel. A hibák megnevezik a szolgáltatást, jogosultsági és védelmi korlátokat. ([@digital-bombyx](https://github.com/digital-bombyx) [#112](https://github.com/Ray-lea/Argus/pull/112), [#168](https://github.com/Ray-lea/Argus/issues/168))
- **Memóriaértékek**: A memóriaösszetétel sávozása a tömörített használt memóriát jelöli; rámutatás becsült tárolt adatot és megtakarítást mutat. A folyamatok memóriakártyái tisztázzák a rendszerhasználat, privát munkakészlet és csoportösszeg jelentését. ([@digital-bombyx](https://github.com/digital-bombyx) [#81](https://github.com/Ray-lea/Argus/pull/81), [#122](https://github.com/Ray-lea/Argus/issues/122))
- **NPU**: A Teljesítmény a Windows által azonosított NPU-k nevét, kihasználtságát és 60 másodperces diagramját mutatja; a felismert NPU-k kikerülnek a GPU-listából. ([@SpookySandwich](https://github.com/SpookySandwich) [#140](https://github.com/Ray-lea/Argus/pull/140), [#135](https://github.com/Ray-lea/Argus/issues/135), [#148](https://github.com/Ray-lea/Argus/issues/148))
- **CPU-diagramok és lemezrészletek**: Az összesített/logikai nézet és magtípusszűrés a diagram menüjébe került. Szűk helyen a logikai diagramok előbb az órajelet, majd a címet hagyják el, olvasható aránnyal. A SMART nyers értékek alapból decimálisak; a hexadecimális váltás minden lemezre és újraindításra érvényes.
- **Hardveres gyorsítás**: A Beállítások → Animációk új kapcsolója alapból be van kapcsolva. Kikapcsolva a felület azonnal CPU-megjelenítésre vált GPU nélkül. ([#127](https://github.com/Ray-lea/Argus/issues/127))
- **Érintés**: Koppintás, dupla koppintás, húzásos görgetés, hosszú érintéses menü és görgetősávhúzás Windows-érintőképernyőn. A továbbított érintések működtetik a főablakot, a fókuszált mezők szükség szerint érintőbillentyűzetet nyitnak. ([#73](https://github.com/Ray-lea/Argus/issues/73))
- **Névjegy**: Diagnosztikai információk másolása egy kattintással verziót, futási állapotot, hardvert és kijelzőadatokat ad hibajegyhez. A weboldal és GitHub-kártyák alatt közvetlen letöltés-, útmutató-, változásnapló-, hibajegy-, beszélgetés- és kiadáshivatkozások vannak.
- **Rendszergazdai programok helye**: A szolgáltatás, Feladatkezelő-helyettesítés és rendszergazdai példányok állandó fájlnévvel közös `Program Files\Argus Privileged` mappába kerülnek, így az útvonalas biztonságiszoftver-kivételek frissítéskor érvényesek maradnak. Program Fileson kívüli telepítésnél információs ikon jelzi a helyüket. ([@digital-bombyx](https://github.com/digital-bombyx) [#154](https://github.com/Ray-lea/Argus/pull/154), [#136](https://github.com/Ray-lea/Argus/issues/136), [#159](https://github.com/Ray-lea/Argus/issues/159))

### Teljesítmény

- **Rajzolás**: Frissítés, rámutatás és kattintás csak a változott régiókat rajzolja, kevesebb GPU-munkával a listák és ikonanimációk során. Kiadási mérésben a folyamatgörgetés képkockánként körülbelül 40%-kal kevesebb CPU-ciklust igényel. Gyorsítás nélkül a görgetés és oldalváltás is újrahasználja a már kirajzolt tartalmat.
- **Első értékek**: Rövidebb kezdeti adatgyűjtési várakozás, hamarabb látható első értékekkel. ([@hayxe1](https://github.com/hayxe1) [#119](https://github.com/Ray-lea/Argus/pull/119))

### Javítások

- **Lemezrészletek kékhalála**: Hőmérséklet- és NVMe-lekérdezés előtt ellenőrzi a vezérlő illesztőprogramját, elkerülve az érintett Intel RST VMD rendszerek kékhalálát; kihagyott adat Ismeretlen. Olvasás alatt vagy két percen belüli rendellenes kilépés után a következő indítás szünetelteti az automatikus olvasást, Olvasás mindenképpen lehetőséggel. ([#48](https://github.com/Ray-lea/Argus/issues/48), [#133](https://github.com/Ray-lea/Argus/issues/133), [#160](https://github.com/Ray-lea/Argus/issues/160))
- **Eszközalvás**: Kikapcsolt diszkrét GPU érzékelőlekérdezéseit kihagyja hibrid laptopon, Alvó jelzéssel és indokkal. Az üresjárati merevlemez utolsó hőmérséklete megmarad, leállás után nincs új hőmérséklet-kérés. ([#147](https://github.com/Ray-lea/Argus/issues/147))
- **CPU-értékek**: Az üresjárati ciklusokból számolt használat nem számolja terhelésnek az üresjárati hurkot. Javítva a Windows 10 hibrid órajelhiánya és a P/E-magok megkülönböztetése egyes Intel processzorokon. ([#137](https://github.com/Ray-lea/Argus/issues/137))
- **GPU-értékek**: Integrált GPU-n a megosztott memória nem számít dedikáltnak. Hardver-GPU nélkül a szoftveres rajzolás nem folyamat-GPU-használat, a GPU-oszlopok rejtettek. Indításkor felismert GPU esetén illesztőprogram-frissítés vagy új GPU újraindítás nélkül helyreáll vagy megjelenik.
- **Lemezértékek**: Javítva az USB-merevlemezek SMART-hiánya és ismeretlen állapota, valamint virtuális meghajtók, például Google Drive betűjelének téves megjelenése a 0. lemeznél.
- **Fájlfoglalások**: Szokatlanul sok rendszerleírónál is működik a keresés. A szolgáltatás és helyi keresés ismétlődő hibái egyszer látszanak; már telepített szolgáltatásnál nem kér újabb engedélyezést.
- **Folyamatbefejezési védelem**: Ha nem ellenőrizhető a kritikus rendszerfolyamat-jelleg, megtagadja a befejezést egyedi, csoportos és fa-műveletnél is. ([@hayxe1](https://github.com/hayxe1) [#77](https://github.com/Ray-lea/Argus/pull/77))
- **Folyamatok oldal**: Keresés és csoportnyitás/-zárás megtartja az oszlopszélességeket; szüneteltetett rendezéskor gyermekbontás megtartja a sorrendet. Javítva a felhasználócsoport-menü, kijelölt sor dupla kattintására bezáródó részletek és hibás karakterek a nevekben/verziókban.
- **Ugrás történeti folyamathoz**: PID, név és indítási idő ellenőrzése elkerüli az újrafelhasznált PID más folyamatának kijelölését. ([@hayxe1](https://github.com/hayxe1) [#76](https://github.com/Ray-lea/Argus/pull/76))
- **Szolgáltatás- és indítási listák**: Tartalomhoz igazodó oszlopok, határra dupla kattintva automatikus szélesség, mentett kézi szélességek. Nem olvasható indítási állapot tömören Nem érhető el.
- **Szolgáltatás és rendszergazdai mód**: Javított rendszermappa-felismerés az engedélyezési blokkolás ellen. Hiányzó szolgáltatásfájl Sérült állapotot és javítás/eltávolítás gombot kap. Áramkimaradás frissítés vagy törlés alatt használható fájlokat hagy; az Argus eltávolítása regisztrációtörlés után is takarít. ([#111](https://github.com/Ray-lea/Argus/issues/111))
- **Feladatkezelő helyettesítése**: Biztonsági szoftver vagy más program általi visszavonáskor Helyettesítés eltávolítva jelenik meg a Beállításokban és útmutatóban. Rendellenesen leállt karbantartó segéd hibája kilépési kódot is tartalmaz.
- **Telepítési és betöltési biztonság**: A telepítő ellenőrzi és védi az alkalmas mappákat, csak rendszergazdai és rendszerírást engedve. Új interaktív telepítésnél magyarázza a nem védhető helyet, folytatás vagy másik mappa választásával. Importált rendszer-DLL-t csak rendszermappából tölt, a futtatási mappa azonos nevű fájlját figyelmen kívül hagyja. ([#136](https://github.com/Ray-lea/Argus/issues/136))
- **Ablakmegjelenítés**: Javítva a hiányzó maximalizálási/visszaállítási rendszerátmenet, értesítési területről elvesző teljes méret, első indításkor vagy Feladatkezelőből más ablakok mögötti megnyitás. ([#126](https://github.com/Ray-lea/Argus/issues/126), [#142](https://github.com/Ray-lea/Argus/issues/142))
- **Méretezés és görgetés**: 125% vagy 150% körüli rendszer-/felületméretezésnél nem ragadnak alul az oldalak, a párbeszédpanelek görgethetők. A méretezési mező három számjegyet befogad, az oszlopválasztók és tippek nem vágják a betűk alsó részeit. ([#164](https://github.com/Ray-lea/Argus/issues/164))
- **Menük és párbeszédpanelek**: Helyi menük és almenük azonnal záródnak, a listák a vezérlőből nyílnak és oda húzódnak vissza. A párbeszéd középről nagyítva-halványítva nyílik, tompítja az ablakgombok hátterét, bezáráskor zsugorodik. Az elemleírás nem takarja a menüt, inaktív elem nem kap figyelmeztető/rámutatási kiemelést. ([#141](https://github.com/Ray-lea/Argus/issues/141))
- **Elrendezés**: A Teljesítmény áttekintése alapablakban nem lóg túl; széles ablakban a Beállítások megfelelően bővül, a párbeszédpanelek elrejtik a szükségtelen görgetősávokat.
- **Képernyőolvasók**: Oldalcímek, leírások, teljesítményértékek és cellák olvashatók, a vezérlők váltás és frissítés után is elérhetők. A beállításkapcsolók és számmezők akadálymentes neve a beállítás címe. ([#115](https://github.com/Ray-lea/Argus/issues/115))
- **Felületi szöveg**: Rövidebb leírások, egységes CPU-, GPU-, I/O-terminológia és hardveregységek minden nyelven; javított orosz hibák, nyelvtan és egységszóközök. ([@Dimmitrius](https://github.com/Dimmitrius) [#93](https://github.com/Ray-lea/Argus/pull/93) [#95](https://github.com/Ray-lea/Argus/pull/95) [#96](https://github.com/Ray-lea/Argus/pull/96) [#98](https://github.com/Ray-lea/Argus/pull/98) [#100](https://github.com/Ray-lea/Argus/pull/100) [#101](https://github.com/Ray-lea/Argus/pull/101) [#102](https://github.com/Ray-lea/Argus/pull/102) [#103](https://github.com/Ray-lea/Argus/pull/103) [#104](https://github.com/Ray-lea/Argus/pull/104) [#105](https://github.com/Ray-lea/Argus/pull/105) [#106](https://github.com/Ray-lea/Argus/pull/106) [#108](https://github.com/Ray-lea/Argus/pull/108) [#109](https://github.com/Ray-lea/Argus/pull/109))

### Frissítési tudnivalók

- **Emelt jogosultságú szolgáltatás**: Telepítővel vagy frissítővel a szolgáltatás és Feladatkezelő-példány is frissül. Hordozható fájlcsere után a Beállítások → Engedélyek → Emelt jogosultságú szolgáltatás → Szolgáltatás frissítése parancsot kell jóváhagyni.
- **Rendszergazdai programok helye**: Telepített frissítés vagy hordozható szolgáltatásfrissítés után a példányok automatikusan a `Program Files\Argus Privileged` mappába költöznek. A régi útvonal biztonságiszoftver-kivételét egyszer az új helyre is hozzá kell adni.
- **Oldalparancsok**: Az Összetevők Ctrl+7, a Beállítások Ctrl+8, a Névjegy Ctrl+9 lett.
- **Beállítások és előzmények**: Frissítés után alapból az utolsó öt perc nyílik, majd az új választás megmarad. A mentett UDP állapotszűrő Összesre vált, a Protokoll oszlopban újra alkalmazható. A beállításfájl csak az alapértéktől eltérőket menti, így a változatlan opciók a későbbi alapértékeket követik.

## [0.5.0](https://github.com/Ray-lea/Argus/compare/v0.4.0...v0.5.0) - 2026-11-12

A v0.5.0 folyamatfelfüggesztést és -folytatást, felhasználói csoportosítást, négy információs oszlopot és tartalomhoz igazodó oszlopszélességet hoz. A Teljesítmény eszközei elrejthetők és átrendezhetők. A felület hagyományos kínai, spanyol, német, japán, francia és orosz nyelven is elérhető. A kiadás elkerüli az egyes Intel RST rendszereket indítás után lefagyasztó kérelmeket, javítja az USB-lemezek biztonságos eltávolítását, és csökkenti a rejtett ablak memória- és CPU-használatát.

### Új funkciók

- **Felfüggesztés és folytatás**: Folyamat- és alkalmazáscsoport-menüben elérhető. Kritikus rendszerfolyamat, Asztali ablakkezelő és az Argus nem függeszthető fel; más folyamatnál megerősítés szükséges. A név mellett Felfüggesztve jelzés jelenik meg. ([@digital-bombyx](https://github.com/digital-bombyx) [#65](https://github.com/Ray-lea/Argus/pull/65))
- **Folyamatinformációs oszlopok**: Négy új, alapból rejtett oszlop: Fájlverzió, Architektúra, Emelt jogosultság és Parancssor. A fejlécmenüben vagy oszlopválasztóban engedélyezhetők. ([@digital-bombyx](https://github.com/digital-bombyx) [#72](https://github.com/Ray-lea/Argus/pull/72))
- **Oszlopszélességek**: Automatikusan a tartalomhoz igazodnak, jobb oldalt üres helyet hagyva. A határ húzása kézi szélességet ad, dupla kattintás automatikusra állít. A Teljes szélesség opció a maradékot a Név oszlopnak adja.
- **Felhasználói csoportosítás**: A Nyelv és megjelenés alatt Automatikus, Mindig csoportosít és Soha nem csoportosít választható. Automatikusan csak több bejelentkezett felhasználónál csoportosít. A csoportsor menüje fiókkezelést és kijelentkeztetést kínál.
- **Rendszerfolyamatok elrejtése**: A Folyamatok és Kapcsolatok új kapcsolója alapból ki van kapcsolva, oldalanként külön értékkel. A mindig látható és további rejtett programok listája a Beállításokban szerkeszthető. ([#32](https://github.com/Ray-lea/Argus/issues/32))
- **Folyamatfa és áttekintősáv**: A fa összecsukva indul, a fejlécmenü minden elemet kibont vagy összecsuk. Az áttekintősáv Automatikus, Mindig látható vagy Rejtett lehet; rövid ablaknál az automatikus elrejti.
- **Teljesítmény eszközlistája**: Jobb kattintással elrejthető eszköz, vagy a Megjelenített eszközök almenüben kiválasztható. Húzással rendezhető, a lemezek szám, betűjel vagy egyéni sorrend szerint.
- **CPU többmagos nézete**: Minden logikai diagram mutat kernelidőt, amely a menüből elrejthető. Az Intel LP E-mag külön színt és szűrőt kap. A diagramok lehetőség szerint teljes sorokat töltenek ki.
- **Hardveradatok**: A GPU illesztőprogram-verziót és -dátumot, DirectX-verziót és funkciószintet mutat. Több SATA SSD-hez élettartam és olvasott/írt adatmennyiség érhető el. HDD-nél bekapcsolt órák, indítás/leállítás, áthelyezett és függő szektorok is látszanak.
- **Felületi nyelvek**: Hagyományos kínai, spanyol, német, japán, francia és orosz felület, értesítési terület, rendszerüzenetek és telepítő. A számok és dátumok a Windows területi formátumát követik. ([@abc0922001](https://github.com/abc0922001) [#45](https://github.com/Ray-lea/Argus/pull/45), [@Rimuwu](https://github.com/Rimuwu) [#51](https://github.com/Ray-lea/Argus/pull/51), [@s0ftw4r8](https://github.com/s0ftw4r8) [#52](https://github.com/Ray-lea/Argus/pull/52), [@khativari](https://github.com/khativari) [#55](https://github.com/Ray-lea/Argus/pull/55), [@hayxe1](https://github.com/hayxe1) [#62](https://github.com/Ray-lea/Argus/pull/62))
- **Kiadási megjegyzések**: A Névjegy és frissítési panel a felület nyelvét használja. A Beállítások → Frissítések újdonságparancsa megnyitja, teljes kibontás/összecsukás gombokkal. Az átmenetek a Felületi animációkat követik.
- **Ikonok és mozgás**: Lucide-ikonok. Gombra vagy navigációs elemre mutatva egyetlen rövid animáció játszódik le; kikapcsolt Felületi animációknál nem.
- **Ablak és értesítési terület**: Külön Ablakátmenetek kapcsoló; visszanyitáskor alapoldal is választható. Az alapablak 1000×680, a minimum 640×480 lett. ([#27](https://github.com/Ray-lea/Argus/issues/27), [#40](https://github.com/Ray-lea/Argus/issues/40))
- **Feladatkezelő helyettesítése**: Új Windows Feladatkezelő egyszeri megnyitása gomb, a helyettesítés módosítása nélkül.
- **Értesítések és emlékeztetők**: A hordozható kiadás az útmutatóban és jobb alul leírja eltéréseit és letöltési linkeket ad. A legfeljebb napi Csillagozási emlékeztető a Frissítések alatt kikapcsolható. Az Ez a gép feletti tippek összecsukhatók.
- **Telegram-csatorna**: Névjegy → Projekt és támogatás alatt új Telegram-csatorna. A csatlakozás [t.me/argustask](https://t.me/argustask) címet nyit, a másolás a hivatkozást másolja.

### Teljesítmény

- **Háttérmemória**: A Memória felszabadítása rejtett állapotban a megadott idő után (alapból tíz perc) elengedi a diagramképeket és visszaadja a szabad memóriát a Windowsnak. Minden ablak rejtésekor vagy kis méreténél csökken a felület CPU-ja. Mintavétel, előzmények és szabályok tovább futnak. ([@SpookySandwich](https://github.com/SpookySandwich) [#54](https://github.com/Ray-lea/Argus/pull/54))

### Javítások

- **Rendszerfagyás**: Nem olvas hőmérsékletet Intel RST és más RAID-vezérlők mögötti lemezekről. Egyes illesztőprogramok nem válaszolnak erre, pár másodperccel indítás után lefagyasztva a rendszert. E lemezek hőmérséklete ismeretlen. ([#48](https://github.com/Ray-lea/Argus/issues/48))
- **USB-lemez biztonságos eltávolítása**: A figyelés már nem tartja foglalva az USB-lemezt, a Windows biztonságosan eltávolíthatja. ([#57](https://github.com/Ray-lea/Argus/issues/57))
- **Lemezlista és teljesítmény**: Javítva az eszközadatot, de teljesítményt nem mutató egyes NVMe-lemezek és a számlálóhiány miatt eltűnő lemezek.
- **Lemezrészletek**: A SMART-értékek az attribútumnevekhez közel maradnak, nagy csoportközök nélkül; a nyers értékek keskeny ablakba is férnek. A normál állapot zöld, a hőmérséklet és tartalék küszöb szerinti színt kap.
- **Folyamatadatok**: Lassú rendszerlekérdezésnél tovább frissül a lista az utolsó érvényes értékekkel; kilépett folyamat nem marad benne. A művelet a kijelzett állapotot szüneteltetett frissítésnél is módosítja. ([#66](https://github.com/Ray-lea/Argus/issues/66))
- **Folyamattábla**: A hatékonysági és rögzítési ikon a név mellé került. A fejlécek a cellákhoz igazodnak, a használati értékek százalékjelet is mutatnak.
- **Kapcsolatok**: Tulajdonos nélküli kapcsolat Nincs tulajdonos folyamat jelzést kap.
- **CPU-értékek**: Helyes hibrid sebesség és egyes hatmagos Ryzenek magonkénti feszültsége/hőmérséklete. Az Intel belső olvasás nem áll le időnként, a hőmérsékletgörbe nem szakad meg. ([#58](https://github.com/Ray-lea/Argus/issues/58))
- **Engedélyezés és eltávolítás**: Program Files vagy futtatási mappa engedélyváltozása után is visszavonható és eltávolítható. Már futó PawnIO is használható. Eltávolítás nem hagy Argus Sensor Setup és üres Argus Runtime mappát. ([#46](https://github.com/Ray-lea/Argus/issues/46))
- **Indítási jogosultságok**: Telepítés és frissítés után először az asztali fiók jogosultságával indul, a parancsikonhoz hasonlóan. Rendszergazdai Argus újraindíthatja a már emelt Intézőt a jogosultságai megtartásával.
- **Ablakmegjelenítés**: Visszaállítás után a felület kitölti az ablakot; Feladatkezelőből hidegen induló teljes méretű ablak teljesen látszik. Windows 11 21H2-n nem átlátszó a háttér. Más alkalmazásra váltás után az Argus nem marad fölötte. ([#44](https://github.com/Ray-lea/Argus/issues/44), [#37](https://github.com/Ray-lea/Argus/issues/37), [#35](https://github.com/Ray-lea/Argus/issues/35))
- **Értesítési terület**: Ablakbezárás után nem marad magas CPU-használat. Frissítés után az ikon megtartja helyét, nem kerül a túlcsordulási területre. ([#31](https://github.com/Ray-lea/Argus/issues/31))
- **Felületi megjelenítés**: A frissítési panel töltés közben középen, a fájlfoglalási panel eredménykor helyben marad. Rövid ablakban a teljes Névjegy görgethető. A szövegmezőmenük a felület nyelvét használják. ([#39](https://github.com/Ray-lea/Argus/issues/39))
- **Számok és megjelenítés**: A frissülő számok nem mozognak. Javított világos szövegszélek sötét háttéren, megszűntek az áttekintősáv alatti színes hibapontok.
- **Stabilitás**: Érvénytelen kijelzőidőzítés vagy sok sikertelen adaptercím-lekérdezés nem lépteti ki az Argust. Egyidejű grafikushelyreállítás és ablakbezárás nem akasztja meg a felületet.
- **Nagy betűk, szabályok és indítási elemek**: Nagy betűnél a teljesítményérték nem fedi a specifikációt. Nem ASCII programnévnél a menü nem hoz létre kettős szabályt. Csomagolt alkalmazások indítási feladatainak olvasása nem omlaszt össze. ([@hayxe1](https://github.com/hayxe1) [#59](https://github.com/Ray-lea/Argus/pull/59))
- **Build típusa**: A Beállítások, Névjegy és állapotsáv a futó program Fejlesztői build, Béta vagy Stabil típusát jelzi. A frissítési csatorna ettől függetlenül választ forrást.

### Frissítési tudnivalók

- **Emelt jogosultságú szolgáltatás**: Protokoll 11. Telepítős és alkalmazáson belüli frissítés a szolgáltatást és helyettesítő példányt is frissíti. Hordozható fájlcsere után a Beállítások → Engedélyek → Emelt jogosultságú szolgáltatás → Szolgáltatás frissítése parancsot jóvá kell hagyni.
- **Beállítások és előzmények**: Megmaradnak. Első indításkor az Ablakátmenetek az előző Felületi animációk ablakátmeneti értékét veszi át.

## [0.4.0](https://github.com/Ray-lea/Argus/compare/v0.3.4...v0.4.0) - 2026-11-06

A v0.4.0 Tauri, SolidJS és WebView2 helyett natív Rust + GPUI Kit felületre vált, elhagyva a böngészőmotor költségét, új DirectX-megjelenítéssel és interakciókkal. Javulnak a nagy frissítésű animációk, diagramok, mintavétel és háttérhasználat. Új az egyéni folyamatoszlop, lemezállapot és SMART, bővebb Intel integrált grafikus adat és több elrendezés. Elindult az [Argus weboldal](https://argustask.com/en/) és a hivatalos frissítési tükör.

### Új funkciók

- **Testreszabható folyamatoszlopok**: 40 oszlop hat kategóriában: Általános, CPU, Memória, Lemez és I/O, Hálózat, GPU. Dedikált/megosztott GPU-memória, motor, lemezképnév, virtuális címtér, csúcs-munkakészlet, laphibák és összes I/O is választható. A címtér és csúcs-munkakészlet folyamatonkénti. Fejlécmenü kategória-almenüiben folyamatos kapcsolás, kétoszlopos választóban kategóriaszűrés, keresés és rendezés; fejléc- vagy kijelöltoszlop-húzás élő, animált sorrendváltást ad. Az automatikus szélesség a számformátumhoz foglal helyet, a kézi is mentődik. Lista és fa névoszlopa az Alkalmazásokhoz hasonlóan alkalmazásnevet vagy fájlleírást mutat, a fájlnév mellette vagy a Lemezkép neve oszlopban látszik.
- **Lemezállapot és részletek**: Áttekintés/Részletek váltó, igény szerinti NVMe, ATA/SATA, USB-SAT és SCSI/SAS adatokkal: állapot, élettartam, hőmérsékletek és küszöbök, bekapcsolt idő/ciklusok, olvasott/írt bájtok, adathordozó- és I/O-hibák, PCIe-sebesség és SMART. Kézi frissítés lehetséges. A sorozatszám a protokoll gyártói azonosítóját részesíti előnyben, alapból rejtett.
- **Rendszeráttekintés és diagramok**: Széltől szélig futó, a bal oldali számok alatt elhalványuló görbék, felső skálakorlát, teljes kártyás rámutatás, CPU-hőmérséklet, CPU- és GPU-fogyasztás. A CPU-áttekintés egy Fogyasztás értéket mutat, csomagot előnyben részesítve, rámutatva forrással; mindkét görbe a Részletekben marad. A lemez/hálózat lépcsős skálát, az oldalsó előnézet áttetsző másodlagos vonalat használ.
- **Intel integrált grafika**: Bővebb illesztőprogramos hőmérséklet, órajel, feszültség és fogyasztás. Tizedik generációs Core (Comet Lake S/H) esetén IntelMCHBAR kernelszintű modullal és RAPL PP1-gyel hőmérséklet, órajelek, közös memóriaórajel, VID, GT/médiaaktivitás és fogyasztás. Megkülönbözteti az órajelkapuzást az aktív órajeltől, 1 W alatt is mutat fogyasztást, a megfelelő GPU-oldalon. Érvényes RAPL előnyben a Windows nullájával szemben; nem szolgáltatott adat ismeretlen marad.
- **Ablak és elrendezés**: Alapoldal választható az Indítás és értesítési terület alatt. A kibontott navigáció jobb széle húzható, dupla kattintás alaphelyzet. A részletek Folyamat kijelölésekor módja kijelölésre előcsúszik, törlésre elrejtőzik. Előzményidőszak-váltás a jelenig tartó legfrissebb ablakot mutatja. Minimum 1240×800 a teljes elrendezéshez, kisebb elsődleges munkaterületnél automatikusan zsugorodik.
- **Névjegy, kiadási megjegyzések és tükör**: Külön Névjegy (Ctrl+8), web- és GitHub-kártyákkal. Az állapotsáv bal verziójelzése kattintásra megjegyzéseket nyit, jobb kattintásra másol. Kategóriánkénti megjegyzések, kétoszlopos funkciókártyák. Automatikus frissítés GitHub-hiba után hivatalos tükröt, majd GitHub-proxykat próbál; a telepítő- és megjegyzés-aláírásokat továbbra is ellenőrzi.

### Teljesítmény

- **Reakciókészség és nagy frissítésű animáció**: Kevesebb főszálmunka mintafrissítésnél, szövegmérésnél és rajzolásnál; statikus hátterek és kompozíciós rétegek újrahasználata, nagy textúrák párhuzamos raszterizálása. Kikapcsolt HAGS mellett lényegesen kisebb diagram-GPU-terhelés. Az oldalváltás, részletek, görgetés és oszloprendezés a kijelző frekvenciáját követi; a többmagos és motordiagram az ablakéval azonos képkockában méreteződik.
- **Oldalváltás és háttér**: Szolgáltatások, Indítási alkalmazások és Kapcsolatok indítás után előtöltődnek. A felületi beállítások összevont, aszinkron mentése megszünteti a váltási szüneteket. Élő diagram nélküli oldal nem épül újra minden mintánál. Rejtett/kis méretű ablak nem rajzol; diagramrétegek, lejárt ikonok és textúraatlaszok szükség szerint felszabadulnak.
- **Nagy terhelés és memóriahiány**: Összevont értesítési frissítés külön szálon javítja a reakciót terhelt rendszerhéjnál. Memóriahiánynál kisebb diagrampufferek és felbontás tartja életben a görbéket, helyreálláskor visszatér a minőség. Aktiválás jobban kezeli a nagy takaró mindig-felül ablakokat.

### Javítások

- **Folyamatonkénti hálózat**: Javítva az egyes gépeken nulla érték és 0,5 másodpercnél váltakozó nulla vagy késő frissítés.
- **Emelt jogosultságú szolgáltatás**: Javítva a csőcsatlakozás vége előtt leváló kliens miatti kilépés, valamint gyakori olvasások időtúllépése és téves adathiánya.
- **Alkalmazásnevek és ikonok**: A csomagolt MSIX-programok a Feladatkezelő alkalmazásnevét kapják fájlleírás helyett. Javítva a hiányzó ikon/leírás nem elérhető eszközút-leképezésnél vagy megtagadott folyamatelérésnél.
- **Folyamatonkénti GPU-memória**: Rezidens számlálók folyamatonként és fizikai adapterenként deduplikálva, az eltúlzott/kettős értékek javítására. Az elérhetetlenség különbözik a nullától.
- **Intel integrált GPU fogyasztása**: Üresjáratban a CPU-áttekintésen nem jelenik meg és tűnik el ismétlődően.
- **CPU-virtualizálás**: Hyper-V-gazdán bekapcsolt hardvervirtualizálásnál nem mutat Letiltva állapotot.
- **Rendszergazdai indítás**: Javítva az azonos felhasználó- és gépnévnél hibás SID-feloldás, jobb azonosverziós újrafordított példányfelismeréssel.
- **Hosszú munkamenetek memóriája**: Tartalom szerinti ikon-deduplikálás, kilépett útvonalak metaadatainak időszakos eltávolítása és korlátozott kérési sor javítja a sok rövid életű, új útvonalú program miatti növekedést.
- **Külső hivatkozások**: Web-, tároló- és kiadási URL közvetlenül a rendszerhéjhoz kerül köztes Intéző helyett, megszüntetve a böngészőindítás késését.

### Frissítési tudnivalók

- **Rendszerkövetelmények**: Windows 10 22H2 (19045) vagy újabb, Windows 11-gyel együtt, csak x64, DirectX 11-es eszközzel és illesztőprogrammal. A felülethez már nem kell WebView2 Runtime.
- **Beállítások és előzmények**: Megmaradnak. v0.3.3/0.3.4 külön mentett felületi beállításai megmaradnak. v0.3.2-ről vagy korábbról közvetlenül frissítve a csak WebView2-gyorsítótárban lévő elrendezés, megjegyzések és rögzítések alaphelyzetbe kerülnek. A régi WebView2-adatokat az Argus háttérben törli.
- **Emelt jogosultságú szolgáltatás**: Protokoll 10. Telepítő és frissítő a szolgáltatást és helyettesítő példányokat is frissíti. Hordozható fájlcsere után a Beállítások → Engedélyek → Emelt jogosultságú szolgáltatás → Szolgáltatás frissítése parancsot jóvá kell hagyni.

## [0.3.4](https://github.com/Ray-lea/Argus/compare/v0.3.3...v0.3.4) - 2026-10-26

### Javítások

- **Windows Intéző újraindítása**: Javítva az asztal és tálca helyreállításának hibája, ha a régi Intéző kilépési takarításban vagy hibajelentésben akad. Időtúllépésnél csak az ellenőrzött régi példányt fejezi be, megvárja kilépését, majd helyreállítja az asztalt. Ha a Windows már helyreállította, a meglévő példányt használja új indítása helyett. ([#20](https://github.com/Ray-lea/Argus/issues/20))

### Frissítési tudnivalók

- v0.3.x-ről frissítve a beállítások és előzmények megmaradnak.

## [0.3.3](https://github.com/Ray-lea/Argus/compare/v0.3.2...v0.3.3) - 2026-10-26

A kiadás felületméretezést és betűméretet ad, megőrzi az ablak- és listabeállításokat, és frissíti a GPU-használat jelentését.

### Új funkciók

- **Felület méretezése**: A Nyelv és megjelenés alatt 80–150%, alapból 100%; tetszőleges egész százalék, például 113% is támogatott.
- **Betűméret**: 11–20 px alapméret, alapból 13 px. A méretezéssel együtt hat, azonnali és automatikusan mentett. Külön-külön alaphelyzetbe állíthatók.

### Javítások

- **GPU-statisztika**: Kísérlet az egyes számítási terheléseknél alacsony összhasználat, folytatás utáni kiugrás és több GPU/motor eltúlzott összegének javítására. Folyamatmotor-számlálók és elérhető NVIDIA-magkihasználtság egészíti ki az összesítést, látható forrással. ([#19](https://github.com/Ray-lea/Argus/issues/19))
- **Ablak-visszaállítás**: Kilépés és újranyitás megőrzi a méretet, helyet és teljes méretet. Kis méretből kilépve a következő indítás nem marad kicsi; képernyőn kívüli ablak látható területre kerül.
- **Listabeállítások**: Mind a négy lista megőrzi a rendezési oszlopot és irányt; Szolgáltatások és Kapcsolatok a szűrőt is.
- **Beállítástárolás**: A felületi beállítások külön mentődnek, a régi gyorsítótárból automatikusan átkerülnek, annak törlése után is megmaradnak.
- **Elrendezés és ablakvezérlők**: Eszköztár és navigáció keskeny, nagy betűs vagy nagyított ablakhoz igazodik; a teljes méret gomb találati területe helyesen követi a méretezést.

### Frissítési tudnivalók

- v0.3.x-ről frissítve megmaradnak a beállítások és előzmények. A felületi beállítások az első indításkor automatikusan átkerülnek, kézi újrabeállítás nélkül.

## [0.3.2](https://github.com/Ray-lea/Argus/compare/v0.3.1...v0.3.2) - 2026-10-23

Ez a kiadás a visszavont v0.3.1 helyére lép. Javítja a rendszergazdai indításból vagy Feladatkezelőből indított telepített példány téves hordozható-felismerését, amely blokkolta az alkalmazáson belüli frissítést.

### Frissítési tudnivalók

- Ha a telepített példány hordozhatóként nem tud frissíteni, töltse le és futtassa e kiadás telepítőjét; előzetes eltávolítás nem kell. Utána a rendszergazdai és Feladatkezelő-indítás is támogatja a frissítést.

### Javítások

- **Telepített frissítések**: Helyesen ismeri fel a rendszergazdai és Feladatkezelő-példányokat, visszaállítva a keresést, letöltést és telepítést.
- **Hordozható felismerés**: Egy közeli eltávolító nem minősíti telepítettnek a hordozható példányt; az továbbra is kézi letöltéssel frissül.

### Egyéb

- Tartalmazza a v0.3.1 egyszeri engedélyezésű rendszergazdai indítását, valamint Intéző-, CPU-statisztika-, visszaállítás utáni diagram-, szövegkurzor- és frissítéstelepítési javításait.

## [0.3.1](https://github.com/Ray-lea/Argus/compare/v0.3.0...v0.3.1) - 2026-10-23

**Ez a kiadás vissza lett vonva. Funkciói és javításai a v0.3.2 részei.**

Egyszeri engedélyezés után rendszergazdai indítás bejelentkezéskor, parancsikonokból és Feladatkezelőből; Intéző-, CPU-használati és frissítéstelepítési javítások.

### Frissítési tudnivalók

- **Futtatás rendszergazdaként**: Alapból ki. A Beállítások → Engedélyek vagy első indítás kapcsolja be, rendszergazdai fiókkal. Az Argus újraindul, adatokat megtartva. A szolgáltatás, kernelszintű érzékelők és Feladatkezelő-helyettesítés külön engedélyezendő.
- **Telepített verzió**: A telepítő és frissítő a szolgáltatást és helyettesítő példányokat is frissíti.
- **Hordozható verzió**: Fájlcsere előtt lépjen ki. Telepített szolgáltatásnál az új verzió Engedélyek oldalán frissítse. Későbbi kézi frissítésnél az engedélyezett rendszergazdai indítást előbb kapcsolja ki és lépjen ki, cserélje a fájlt, majd az újban kapcsolja be.

### Új funkciók

- **Rendszergazdai indítás**: Egyszeri engedély után bejelentkezés, parancsikon, rögzített ikon és engedélyezett helyettesítésnél Ctrl+Shift+Esc vagy tálcamenü rendszergazdaként indít. A Beállítások és útmutató jelzi az engedélyt és aktuális jogosultságot, kikapcsolási/javítási lehetőséggel. ([#13](https://github.com/Ray-lea/Argus/issues/13))

### Javítások

- **Windows Intéző**: Javítva az általános és emelt újraindítás, utána az asztalhibák és további indítások hozzáférési hibái. A fájlfoglalási panel az asztali rendszerhéjnál Újraindítást kínál közvetlen befejezés helyett, elkerülve az asztal és tálca elvesztését. ([#14](https://github.com/Ray-lea/Argus/issues/14), [#15](https://github.com/Ray-lea/Argus/issues/15))
- **CPU-statisztika**: Elakadt üresjárati számlálónál nem marad 100%-on a használat. ([#12](https://github.com/Ray-lea/Argus/issues/12))
- **Diagramok**: Tálcáról vagy értesítési területről visszaállítva a sorban álló minták nem tömörülnek sűrű tüskékké.
- **Folyamatlista**: Kattintás után nem jelenik meg villogó szövegkurzor; a gépeléses keresés és kínai bevitel megmarad. ([#16](https://github.com/Ray-lea/Argus/issues/16))
- **Frissítés telepítése**: Mutatja a fájlfoglaló folyamatokat és újrapróbálkozást ad, naplózza a hibás lépést és kódot. Más rendszergazdával engedélyezve is olvasható a diagnosztikai napló.

### Ismert korlátozások

- **Kódaláírás**: A kiadási programoknak még nincs Windows-kódaláírása; első indításkor a SmartScreen ismeretlen kiadóra figyelmeztethet. A frissítési aláírás ellenőrzése továbbra is működik.

## [0.3.0](https://github.com/Ray-lea/Argus/compare/v0.2.0...v0.3.0) - 2026-10-22

Új feladat futtatása, Windows Intéző újraindítása és gépadatok másolása; továbbfejlesztett folyamatcsoportok és teljesítménynézetek, Windows 10-kompatibilitási javítások.

### Kompatibilitást érintő változások

- **Előzmények**: Frissítés után új rögzítés indul, az aktuális nap régi fájlja felülíródik. Megőrzéshez előbb [mentse az előzmények mappáját](https://github.com/Ray-lea/Argus/blob/main/docs/guide/README.md#历史).

### Frissítési tudnivalók

- **Telepített verzió**: A telepítő és frissítő a szolgáltatást és Feladatkezelő-helyettesítő fájlokat is frissíti.
- **Hordozható verzió**: Fájlcsere előtt lépjen ki. Telepített szolgáltatásnál a Beállítások → Engedélyek → Szolgáltatás frissítése parancsot jóvá kell hagyni.

### Új funkciók

- **Új feladat futtatása**: Új eszköztárgomb programot, mappát, dokumentumot vagy URL-t nyit, választható rendszergazdai futtatással.
- **Windows Intéző újraindítása**: A Folyamatok Windows Intéző sorának helyi menüjében az Újraindítás paranccsal.
- **Billentyűparancsok**: Ctrl lenyomva szünetelteti a frissítést, felengedve folytatja. Folyamatoknál Alt+E befejezi a kijelöltet. A Beállítások billentyűparancs-súgót kap.
- **Folyamatcsoportok**: Az Alkalmazások nézet alkalmazás-, háttér- és Windows-szakaszokat kap, összecsukható fejléccel és erőforrásösszegekkel.
- **Gyorskeresés**: Gépelés a Folyamatok oldalon keresést indít, kínai bevitellel is. Az aktív szűrők kiemelőszínt kapnak.
- **Gépadatok**: A részletek panel nyitva marad és átméretezhető. Kijelölés nélkül hardveradatokat mutat, amelyek elrejthetők vagy szövegként másolhatók.
- **CPU-oldal**: Áttekintés és Részletek nézet rendezi az adatokat; a processzordiagramok ablakméretezéskor folyamatosan átrendeződnek.
- **GPU-oldal**: Aktív motorok automatikusan megjelennek; motor, elrendezés és diagrammagasság kézzel is választható.
- **Memóriaösszetétel**: Módosított memória is szerepel. A jelmagyarázat ikonjaira mutatva magyarázat látható.
- **Akkumulátorelőzmények**: Az erőforrások mellett töltöttség és töltési/kisütési teljesítmény is rögzíthető.
- **Rögzítések és megjegyzések**: Szolgáltatások, Indítási alkalmazások és Kapcsolatok elemei helyi menüből rögzíthetők és megjegyzéssel láthatók el.
- **Ablakanimációk**: Kis méret, visszaállítás és értesítési területről megjelenítés/elrejtés helyben halványít.
- **Kiadási megjegyzések**: A Beállítások és frissítési panel közös elrendezést, angol megjegyzéseket és a rendelkezésre álló magasságot használja.
- **Diagnosztikai naplók**: Hibás lépés, hibakód, érintett útvonalak, CPU- és GPU-modell segíti a hibabejelentést.
- **Névjegy**: Projekthonlap-hivatkozás.

### Javítások

- **CPU-használat**: Javított alacsony összesített, processzoronkénti és folyamatonkénti érték rövid terhelésnél.
- **Windows 10**: Javítva az áttűnő asztali háttér, üres Windows-beállításablakok és hiányzó folyamatonkénti lemezolvasás/-írás.
- **Feladatkezelő helyettesítése**: Javított beállítási hibák és téves indulási/kilépési üzenetek, biztonságiszoftver-blokkolási útmutatóval.
- **Kernelszintű érzékelők**: Régi PawnIO felismerése/frissítése, valamint hibás vagy elérhetetlen illesztőprogram téves engedélyezett állapotának javítása.
- **Indítási alkalmazások**: Csomagolt alkalmazások, engedélyezés/letiltás és helyes nevek/állapotok.
- **Indítás**: Más rendszergazdai fiók engedélyezése vagy kilépett Intéző mellett is megnyílik az Argus.
- **Folyamatazonosítás**: Javított WebView2-hozzárendelés, azonos nevű független programok szétválasztása és szüneteltetett rendezés csoportjai.
- **Kínai bevitel**: A Folyamatokhoz visszatérés után nem vész el az első karakter.
- **Diagramok**: A bal szél nem vágódik egyre jobban, a rámutatási pont nem akad, szüneteltetéskor nincs ugrás. Simább skálaváltás.
- **Oldalelrendezés**: Görgetősáv megjelenésekor nem tolódnak el az oldalak és panelek.
- **Előzménytárolás**: Az aznapi adat olvasási hibája nem veszíti el a meglévő adatokat.
- **Biztonság**: Frissített alapösszetevők és szigorúbb külsőtartalom-betöltési szabályok a beágyazott oldalon.

### Teljesítmény

- Gyorsabb folyamatlista-görgetés, kevesebb ismételt háttérfrissítés és erőforrásigény.

### Ismert korlátozások

- **Kódaláírás**: A kiadási tanúsítvány intézése folyamatban. Első indításkor a SmartScreen ismeretlen kiadóra figyelmeztethet.

Köszönet @kostyanp95 közreműködéséért az akkumulátorelőzmények támogatásában.

## [0.2.0](https://github.com/Ray-lea/Argus/compare/v0.1.0...v0.2.0) - 2026-10-18

Folyamatonkénti lemezolvasás/-írás, külön kis méretű és értesítési területi frissítési időköz, jobb frissítő és billentyűparancs-beállítások. Több hiba, köztük egyes gépek hosszabb futás utáni összeomlása javítva. Telepített emelt jogosultságú szolgáltatásnál előbb olvassa el a kompatibilitási változásokat.

### Kompatibilitást érintő változások

- **A szolgáltatás frissítendő**: Megváltozott a kommunikáció, a 0.1.0 szolgáltatása nem működik az új verzióval. Szolgáltatás nélkül nincs változás.
- **Telepítős frissítés**: Alkalmazáson belül és kézzel futtatva is bezárja a helyettesítésből indított régi Argust, és azonos rendszergazdai jóváhagyással frissíti a szolgáltatást. A helyettesítés aktív marad, Ctrl+Shift+Esc az új verziót nyitja.
- **Hordozható frissítés**: Fájlcsere után a jelzésben vagy Beállítások → Engedélyek alatt kézzel frissítse és engedélyezze a szolgáltatást; telepítőhiba után is ez szükséges. Addig szolgáltatásfüggő hálózati, lemez- és CPU-érzékelőadat nincs, a rendszergazdai műveletek hibázhatnak. Aktív helyettesítés még a régi verziót nyithatja; a szolgáltatásfrissítés ezt is frissíti és bekapcsolva hagyja.

### Új funkciók

- **Folyamatonkénti lemezolvasás és -írás**: Két rendezhető oszlop másodpercenkénti bájtokkal, alkalmazáscsoportnál összeggel, részletekben is. Az I/O hálózatot és eszközforgalmat is számol, külön marad. Windows 11 24H2-től külön engedély nélkül, régebbin szolgáltatással vagy rendszergazdaként működik, a szolgáltatás engedélye is felsorolja. Adathiánynál — és magyarázat látszik. Keskeny ablakban e két oszlop marad, vízszintes görgetéssel és bal oldali névvel; Szálak, Leírók, PID és I/O korábban rejtődik.
- **Alkalmazáson belüli frissítés**: Ellenőrzött letöltés után a címsor jobb oldalán frissítésgomb, az ikonnál pont, jobb alul verziónként egyszer jelzés jelenik meg. A hordozható nem tölt le, már a megtalálást jelzi. A panel minden köztes verzió változásait kategóriánként és darabszámmal mutatja; a megjegyzések is aláírás-ellenőrzöttek. Jobb kattintásra az adott verzió emlékeztetője elrejthető. Újraindítás után nem kell újra letölteni.
- **Újdonságok frissítés után**: Első ablaknyitáskor megjelennek. A Beállítások → Frissítések kapcsolójával kikapcsolható, ekkor csak jobb alsó jelzés marad. Ugyanott a verzióváltozások bármikor megnyithatók.
- **Háttérfrissítés**: Kis méretben és értesítési területen külön 0,5–30 másodperc, alapból 5, az Adatok és előzmények és első indítás alatt. Öt alatt CPU- és fogyasztási figyelmeztetés, öt felett ritkább előzmények. Előtérbe hozva azonnal frissít. Lassabb háttérütemnél egyszeri jobb alsó jelzés beállításgombbal és letiltással.
- **Billentyűparancs-beállítások**: Kikapcsolás megőrzi a kombinációt, visszakapcsolás helyreállítja. Rögzítés élőben mutatja a lenyomottakat, indokolja az érvényteleneket, alaphelyzetet kínál. Ütközésveszélyes Ctrl/Alt+betű csak megerősítve mentődik. Foglalt kombináció azonnal újrapróbálható, és a másik program kilépése után a következő ablaknyitáskor automatikusan is.
- **CPU-üzemidő**: Másodpercre pontos, például 5 n 14:03:07, minden frissítéskor változik.

### Javítások

- **Összeomlás**: Javítva a használható Intel grafikus adapter nélküli egyes gépek hosszabb futás utáni összeomlása.
- **Elveszett beállítások**: Mentés utáni áramkimaradás vagy kényszerített újraindítás már nem veszíti el őket, nem jelenik meg emiatt újra az útmutató és nem áll vissza a rendszernyelv.
- **Indítás a Windowszal**: Nem veszi át a fókuszt, a billentyűk nem kerülnek láthatatlan Argus-ablakba. Értesítési területre rejtve a felület nem rajzol tovább; CPU/GPU-igénye erősen, memóriája több mint felére csökken.
- **Indítási bejegyzés**: Ctrl+Shift+Esc-ből engedélyezett bejelentkezési indítás a telepített Argusra mutat. Régi helyettesítő példányra mutató bejegyzés javul, miután az új Argust egyszer Startból vagy máshonnan megnyitják.
- **Háttérfrissítés**: A tényleges ütem egyezik a beállítottal, az 5 másodperc nem 6 vagy 10. Általános jogosultsággal, szolgáltatással a hálózati oszlop nem tűnik el röviden visszaállításkor.
- **Ablak**: Teljes méretben nem jelennek meg kettős ablakgombok; a képernyő legfelső pontján is húzható.
- **Telepítő és eltávolító**: A befejezési Bezárás, eltávolítási Mégse és jelölőnégyzetsor valóban középen, nem kissé balra van.
- **Telepítős frissítés**: Bezárja a Ctrl+Shift+Esc-ből vagy régi indításból még futó régi Argust, így az új indítás nem kerül át hozzá. Nem kell előbb az értesítési területen kilépni.
- **Eltávolítás**: A helyettesítésből indított Argust is bezárja. Korábban háttérben maradva adatot írt vissza újratelepítéskor, és kihagyta az első útmutatót törölt adatok ellenére. Ha nem minden adat törölhető, a megmaradt mappákat felsorolja.
- **Első indítás**: Lenyomva tartott Ctrl+Shift+Esc Esc billentyűje nem zárja be és nem jelöli késznek az útmutatót.
- **Billentyűparancs rögzítése**: A jelenlegi kombináció vagy hosszabban tartott billentyű nem rejti el véletlenül az ablakot. Nem amerikai kiosztásnál a rögzített és kiváltó billentyű egyezik. Shift+Backspace és Win+Backspace nem törli tévesen.
- **Kombinációk**: Új kombináció Ctrl, Alt vagy Win módosítót igényel, néhány kivétellel, például F13–F24. Gépelést zavaró Shift+betű és gyakori szerkesztési/rendszerparancs, például Ctrl+C vagy Alt+F4 nem fogadható el. A mentett kombinációk megmaradnak.
- **Billentyűparancsok**: A numerikus billentyűk nem regisztrálódnak másként. Sikertelen beállításmentés nem hagy eltávolíthatatlan extra parancsot. A hiba oka a felület nyelvén látszik; az útmutató foglaltságnál csak az okot és későbbi módosíthatóságot jelzi.
- **Feladatkezelő helyettesítése**: Szolgáltatásfrissítés aktívan tartja és az új Argusra frissíti, külön visszakapcsolás nélkül. Engedélyezési hiba megnevezi a lépést és lehetséges okot, például beállításjegyzék-védelmet. Más program beállításánál felsorolja az érintett értékeket. Kikapcsolás után más eszköz, például Process Explorer átvétele nem akadályoz szolgáltatásfrissítést/-eltávolítást. Sikertelen próbálkozás nem hagy külön Argus-másolatot; a régi maradványok frissítéskor, helyettesítésváltáskor és szolgáltatáskarbantartáskor törlődnek, ha nem futnak.
- **Folyamatok**: Kijelölés nélküli részletnyitás kijelölést kér. Nyitott helyi menü vagy megerősítés alatt az állapotsáv nem jelez rámutatási rendezésszünetet, és a lista nem rendeződik át a megerősítés megjelenésekor. Mutató alatti listából billentyűvel oldalváltás nem hagyja a jelzést más oldalon.
- **Diagramok**: A jobb szél közelében a rámutatási pont nem akad.
- **Frissítési csatornaváltás**: Keresés vagy letöltés közben Stabil/Béta váltás az új csatornán ellenőriz, nem ajánlja a régit.
- **Diagnosztikai napló**: Rendszerhibakód szerepel általános művelethiba helyett, amely korábban nem angol rendszeren gyakori volt. Indításkor a szolgáltatás elérhetetlenségének oka, például verzióütközés vagy időtúllépés is naplózódik.

### Teljesítmény

- **Folyamatok oldal**: A kis processzorhasználati sávok rajzolása olcsóbb. Mozgó diagramok képkockánként körülbelül harmadával kevesebb adatot küldenek a GPU-nak; a WebView2 I/O nagy része ebből ered, így az is csökken.

### Ismert korlátozások

- **Lemezolvasás és -írás**: A Windows 11 24H2-től használt módszert csak 26300-as builden ellenőrizték; régebbi verziók szolgáltatásos/rendszergazdai útja még nem ellenőrzött. Tartós — esetén diagnosztikai naplóval kérjük jelenteni, benne az olvasási hiba okával.
- **Kódaláírás**: A program még nincs kódaláírva, első indításkor a SmartScreen ismeretlen kiadóra figyelmeztethet.
- **Egyéb**: További [ismert hibák](https://github.com/Ray-lea/Argus/blob/main/docs/known-issues.md) a GitHubon (kínaiul).

## 0.1.0 - 2026-10-16

Az Argus első nyilvános kiadása.

### Új funkciók

- **Folyamatok**: Alkalmazás-, fa- és listanézet; névrendezésnél Alkalmazások és Háttérfolyamatok. CPU, memória, I/O, GPU, szolgáltatással vagy rendszergazdaként hálózati forgalom. Keresés, folyamat- és fabefejezés, parancssor, felhasználó, integritás és további részletek; alkalmazáscsoportnál összesítve.
- **Prioritás és hatékonysági mód**: Helyi menüből vagy minden programindításkor alkalmazott szabállyal.
- **Teljesítmény**: CPU magonként, P/E-magok, frekvencia, hőmérséklet, fogyasztás, üresjárati állapot; memória, lemez, hálózat, GPU (NVIDIA, AMD és Intel wattértékkel) és akkumulátor. Kijelzőfrekvenciát követő, ablakhoz igazodó görbék; ritkább részletek kibontott kártyákban.
- **Kernelszintű érzékelők (választható)**: Beállításokból vagy útmutatóból bekapcsolva a szolgáltatás és hivatalos PawnIO belső CPU-adatokat olvas: maghőmérséklet/-feszültség, fogyasztás és korlátállapot, AMD SMU, támogatott alaplapok ventilátora, feszültsége és hőmérséklete.
- **Szolgáltatások és indítási alkalmazások**: Szolgáltatásindítás, -leállítás és indításitípus-váltás; indítási alkalmazások engedélyezése/letiltása a Windows Feladatkezelőével azonos kapcsolóval.
- **Kapcsolatok és portok**: TCP- és UDP-végpontok tulajdonos folyamatokkal, pontos portkeresés, IPv4 TCP-kapcsolatok lezárása.
- **Fájlfoglalások**: Fájl vagy mappa ablakra húzása megkeresi a használó folyamatokat Restart Managerrel és leírófelsorolással, az aktuális munkamappaként használókat is.
- **Előzmények**: Hét nap erőforrás-használata; időpontra kattintva az akkori legaktívabb folyamatok.
- **Értesítési terület**: Ctrl+Alt+Esc globális parancs megjelenít vagy elrejt; rejtve csekély használat.
- **Választható emelt jogosultságú szolgáltatás**: Egyszeri rendszergazdai jóváhagyás után általános felület is kezelhet rendszerfolyamatokat, automatikus szabályokat, folyamatonkénti hálózatot, szolgáltatásokat és kapcsolatlezárást.
- **Feladatkezelő helyettesítése**: Ctrl+Shift+Esc és más indítási pontok az Argust nyithatják. Önálló helyreállító eszköz felület és szolgáltatás nélkül is működik.
- **Alkalmazáson belüli frissítések**: Stabil és Béta csatorna, választható GitHub-tükör; csak ellenőrzött aláírású verzió települ.
- **Megjelenés**: Az eszköztár címsor is; navigáció alatta vagy bal oldalt. Mica és rendszerszín, alapból Windowst követő vagy kézzel választott világos/sötét téma.
- **Telepítés és eltávolítás**: Egyoldalas, Windows világos/sötét módját követő telepítő, helyben frissítéssel. Eltávolítás a beállításokat, előzményeket és naplókat is törölheti.
- **Nyelvek és első indítás**: Egyszerűsített kínai és angol felület, értesítési terület és telepítő, alapból Windows-megjelenítési nyelvvel. Az útmutató nyelvet, megjelenést, frissítést, értesítési területet és más alapokat állít, opcionálisan szolgáltatást telepít, kernelszintű érzékelőt vagy helyettesítést kapcsol.

### Ismert korlátozások

- A program még nincs kódaláírva, első indításkor a SmartScreen ismeretlen kiadóra figyelmeztethet.
- A CPU belső érzékelőihez kernelszintű érzékelők szükségesek (szolgáltatás és PawnIO); támogatott processzorok és alaplapok a [hardveradatoknál](https://github.com/Ray-lea/Argus/blob/main/docs/guide/hardware-data.md#消费级硬件兼容范围) találhatók (kínaiul).
- További [ismert hibák](https://github.com/Ray-lea/Argus/blob/main/docs/known-issues.md) a GitHubon (kínaiul).
