//! Tests of dates and numbers in many languages. `languages.mjs` takes them from Node, so what is expected here is what Node
//! says. Spaces that keep a number together are shown as `_`.

use super::*;
use crate::script::languages;

/// What a script prints that can use `show(…)` for texts with such spaces.
fn shown(code: &str) -> Vec<String> {
    let start = "const show = (...texts) => console.log(texts.join(' | ').replace(/[\\u00a0\\u202f]/g, '_'));";
    js(&format!("{start}{code}"))
        .lines()
        .map(Into::into)
        .collect()
}

#[test]
fn dates_look_like_in_many_languages() {
    let out = shown(
        r#"
        const day = new Date(Date.UTC(2026, 4, 6, 15, 4, 9)), utc = { timeZone: 'UTC' };
        for (const name of ['vi-VN', 'de-DE', 'fr-FR', 'es-MX', 'pt-BR', 'pl', 'ru', 'ja-JP', 'ko', 'zh-CN', 'zh-TW', 'th', 'fa', 'ar-EG', 'hi', 'no', 'de-XX'])
            show(day.toLocaleString(name, utc), day.toLocaleDateString(name, { ...utc, weekday: 'long', day: 'numeric', month: 'long' }), day.toLocaleDateString(name, { ...utc, month: 'short', year: 'numeric' }));
        const long = (name, options) => new Intl.DateTimeFormat(name, { ...utc, dateStyle: 'full', timeStyle: 'short', ...options }).format(day);
        show(long('vi'), long('hi'), long('zh-TW', { hour12: true })); show(long('fr-CA'), long('de', { timeStyle: 'long', timeZone: 'Europe/Berlin' }));
        show(...['s', 'l'].map((width) => new Intl.DateTimeFormat('ru', { month: width === 's' ? 'short' : 'long' }).format(new Date(2026, 4, 6))), new Intl.DateTimeFormat('fi', { weekday: 'long', hour: 'numeric', minute: '2-digit', ...utc }).format(day));
        const early = new Date(Date.UTC(2026, 4, 6, 3, 4, 9)), clock = (name, options) => new Intl.DateTimeFormat(name, { ...utc, ...options }).format(early);
        show(clock('de', { weekday: 'short', hour: 'numeric', minute: '2-digit' }), clock('de', { hour: 'numeric', minute: '2-digit' }), clock('zh-TW', { timeStyle: 'short' }), clock('zh-TW', { hour: 'numeric' }), clock('vi', { hour: 'numeric', timeZoneName: 'shortOffset' }));
        const kinds = (name, options) => { const { locale, calendar, numberingSystem, hourCycle } = new Intl.DateTimeFormat(name, { hour: 'numeric', ...options }).resolvedOptions(); return [locale, calendar, numberingSystem, hourCycle].join(); };
        show(kinds('vi'), kinds('fa-IR'), kinds('fa-IR-u-ca-gregory-nu-latn'), kinds('en-US-u-hc-h23'), kinds('th', { calendar: 'gregory', numberingSystem: 'thai' }));
        const persian = new Intl.DateTimeFormat('fa-u-nu-latn', { ...utc, year: 'numeric', month: 'numeric', day: 'numeric' });
        show(...[[2026, 2, 20], [2026, 2, 21], [2025, 2, 20], [2025, 2, 21], [1979, 1, 11], [2059, 2, 20], [1900, 0, 1]].map(([year, month, day]) => persian.format(Date.UTC(year, month, day))));
        show(new Intl.DateTimeFormat('de', { dateStyle: 'short', ...utc }).formatRange(Date.UTC(2025, 0, 25), day), new Intl.DateTimeFormat('fr', { ...utc, timeZoneName: 'longOffset' }).format(day));
    "#,
    );
    assert_eq!(
        out,
        [
            "15:04:09 6/5/2026 | Thứ Tư, 6 tháng 5 | thg 5 2026",
            "6.5.2026, 15:04:09 | Mittwoch, 6. Mai | Mai 2026",
            "06/05/2026 15:04:09 | mercredi 6 mai | mai 2026",
            "6/5/2026, 3:04:09 p.m. | miércoles, 6 de mayo | may 2026",
            "06/05/2026, 15:04:09 | quarta-feira, 6 de maio | mai. de 2026",
            "6.05.2026, 15:04:09 | środa, 6 maja | maj 2026",
            "06.05.2026, 15:04:09 | среда, 6 мая | май 2026 г.",
            "2026/5/6 15:04:09 | 5月6日水曜日 | 2026年5月",
            "2026. 5. 6. 오후 3:04:09 | 5월 6일 수요일 | 2026년 5월",
            "2026/5/6 15:04:09 | 5月6日星期三 | 2026年5月",
            "2026/5/6 下午3:04:09 | 5月6日星期三 | 2026年5月",
            "6/5/2569 15:04:09 | วันพุธที่ 6 พฤษภาคม | พ.ค. 2569",
            "۱۴۰۵/۲/۱۶, ۱۵:۰۴:۰۹ | چهارشنبه ۱۶ اردیبهشت | اردیبهشت ۱۴۰۵",
            "٦‏/٥‏/٢٠٢٦، ٣:٠٤:٠٩ م | الأربعاء، ٦ مايو | مايو ٢٠٢٦",
            "6/5/2026, 3:04:09 pm | बुधवार, 6 मई | मई 2026",
            "6.5.2026, 15:04:09 | onsdag 6. mai | mai 2026",
            "6.5.2026, 15:04:09 | Mittwoch, 6. Mai | Mai 2026",
            "lúc 15:04 Thứ Tư, 6 tháng 5, 2026 | बुधवार, 6 मई 2026 को 3:04 pm बजे | 2026年5月6日 星期三 下午3:04",
            "mercredi 6 mai 2026 à 15 h 04 | Mittwoch, 6. Mai 2026 um 17:04:09 MESZ",
            "май | май | keskiviikkona 15.04",
            "Mi., 03:04 | 3:04 | 凌晨3:04 | 上午3時 | 03 giờ GMT+0",
            "vi,gregory,latn,h23 | fa-IR,persian,arabext,h23 | fa-IR-u-ca-gregory-nu-latn,gregory,latn,h23 | en-US-u-hc-h23,gregory,latn,h23 | th,gregory,thai,h23",
            "1404/12/29 | 1405/1/1 | 1403/12/30 | 1404/1/1 | 1357/11/22 | 1437/12/29 | 1278/10/11",
            "25.01.25 – 06.05.26 | 06/05/2026 UTC+00:00",
        ]
    );
}

#[test]
fn numbers_look_like_in_many_languages() {
    let out = shown(
        r#"
        for (const name of ['vi-VN', 'de-DE', 'de-AT', 'de-CH', 'fr-FR', 'es', 'pl', 'pt-PT', 'en-IN', 'hi', 'fa', 'ar-EG', 'sv'])
            show((1234.5).toLocaleString(name), (-1234567.891).toLocaleString(name), (0.256).toLocaleString(name, { style: 'percent' }), (1234.5).toLocaleString(name, { style: 'currency', currency: 'EUR' }), (12e5).toLocaleString(name, { notation: 'compact' }), (2e6).toLocaleString(name, { notation: 'compact', compactDisplay: 'long' }));
        const money = (name, currency, options, number = -5) => new Intl.NumberFormat(name, { style: 'currency', currency, ...options }).format(number);
        show(money('vi', 'VND', {}, 25000), money('vi', 'USD'), money('en', 'VND'), money('en', 'USD', { currencySign: 'accounting' }), money('de-CH', 'CHF'), money('nl', 'EUR'), money('ja', 'JPY', {}, 5000), money('en', 'KWD'), money('en', 'CAD'), money('en-CA', 'CAD'));
        show(money('en', 'CAD', { currencyDisplay: 'narrowSymbol' }), money('en', 'USD', { currencyDisplay: 'code' }), money('en', 'USD', { currencyDisplay: 'name' }, 1), money('pl', 'EUR', { currencyDisplay: 'name' }, 3), money('de-AT', 'EUR', { notation: 'compact' }, 2e6), money('de', 'EUR', { notation: 'compact' }, 2345), money('fr', 'USD', { signDisplay: 'always' }, 5));
        const unit = (name, unit, number, unitDisplay) => new Intl.NumberFormat(name, { style: 'unit', unit, unitDisplay }).format(number);
        show(unit('en', 'kilometer', 1.5), unit('de', 'kilometer-per-hour', 90, 'long'), unit('pl', 'day', 2, 'long'), unit('pl', 'day', 5, 'long'), unit('ja', 'kilometer-per-hour', 5, 'long'), unit('en', 'gigabyte', 1, 'narrow'), unit('en', 'gram-per-liter', 3, 'long'), unit('fr', 'percent', 5), unit('en', 'celsius', -3));
        const say = (options, ...numbers) => show(...numbers.map(new Intl.NumberFormat('en', options).format));
        say({ notation: 'compact' }, 999, 999.5, 1050, 99950, 999499, 999500, 123456789, 2.5e15, -1500, 0.0123, 0); say({ notation: 'compact', maximumFractionDigits: 2 }, 1234567, 1e6); say({ notation: 'compact', minimumFractionDigits: 1 }, 1e6);
        show(...[1e3, 15e3, 1e6, 2e9].map((number) => number.toLocaleString('es', { notation: 'compact', compactDisplay: 'long' })), ...[12345, 123456789, 1e16].map((number) => number.toLocaleString('ja', { notation: 'compact' })));
        say({}, 1.0005, 1.0015, 0.1 + 0.2, 1e21, 123456789012345680000n, '123456789012345678901.25', '1e3', '0x10', -0, NaN, -Infinity); say({ maximumFractionDigits: 2 }, 1.005, 2.675, 1.045, -0.001);
        for (const roundingMode of ['ceil', 'floor', 'expand', 'trunc', 'halfCeil', 'halfFloor', 'halfExpand', 'halfTrunc', 'halfEven']) say({ roundingMode, maximumFractionDigits: 0 }, 1.5, 2.5, -1.5, 1.2, -1.7, 2);
        say({ roundingIncrement: 5, minimumFractionDigits: 2, maximumFractionDigits: 2 }, 1.02, 1.025, 1.03, 1.05, 0.01); say({ trailingZeroDisplay: 'stripIfInteger', style: 'currency', currency: 'USD' }, 5, 5.5);
        say({ maximumFractionDigits: 1, maximumSignificantDigits: 3, roundingPriority: 'morePrecision' }, 1.2345, 1234.56); say({ maximumFractionDigits: 1, maximumSignificantDigits: 3, roundingPriority: 'lessPrecision' }, 1.2345, 1234.56);
        say({ useGrouping: false }, 1234567); say({ useGrouping: 'min2' }, 1234, 12345); show((1234).toLocaleString('es', { useGrouping: true }), (1234).toLocaleString('es', { useGrouping: 'auto' })); say({ minimumIntegerDigits: 5 }, 12); say({ signDisplay: 'exceptZero' }, 5, -0.0001, -5); say({ signDisplay: 'negative' }, -0.0001, -5); say({ signDisplay: 'never' }, -5);
        show(...[1e3, 1500, 2e3].map((number) => number.toLocaleString('fr', { notation: 'compact', compactDisplay: 'long' })), (12345678).toLocaleString('mr-u-nu-latn'), money('mr-u-nu-latn', 'EUR', {}, 12345678), (12345678).toLocaleString('mr-u-nu-latn', { style: 'percent' }), new Intl.NumberFormat('pl', { notation: 'scientific', style: 'unit', unit: 'bit', unitDisplay: 'long' }).format(0.2));
        show(new Intl.NumberFormat('en-u-nu-thai').format(1234.5), new Intl.NumberFormat('ar', { numberingSystem: 'arab' }).format(-1234.5), (5).toLocaleString('zh-u-nu-hanidec'));
        const range = (name, a, b, options) => new Intl.NumberFormat(name, options).formatRange(a, b); show(range('en', 3, 5), range('en', 3, 3), range('en', 3, 5, { style: 'currency', currency: 'USD', maximumFractionDigits: 0 }), range('de', 3, 5, { style: 'currency', currency: 'EUR' }), range('en', 3, 5, { style: 'unit', unit: 'kilometer' }), range('ja', 3, 5));
    "#,
    );
    assert_eq!(
        out,
        [
            "1.234,5 | -1.234.567,891 | 26% | 1.234,50_€ | 1,2_Tr | 2 triệu",
            "1.234,5 | -1.234.567,891 | 26_% | 1.234,50_€ | 1,2_Mio. | 2 Millionen",
            "1_234,5 | -1_234_567,891 | 26_% | €_1.234,50 | 1,2_Mio. | 2 Millionen",
            "1'234.5 | -1'234'567.891 | 26% | EUR_1'234.50 | 1.2_Mio. | 2 Millionen",
            "1_234,5 | -1_234_567,891 | 26_% | 1_234,50_€ | 1,2_M | 2 millions",
            "1234,5 | -1.234.567,891 | 26_% | 1234,50_€ | 1,2_M | 2 millones",
            "1234,5 | -1_234_567,891 | 26% | 1234,50_€ | 1,2_mln | 2 miliony",
            "1234,5 | -1_234_567,891 | 26% | 1234,50_€ | 1,2_M | 2 milhões",
            "1,234.5 | -12,34,567.891 | 26% | €1,234.50 | 12L | 20_lakh",
            "1,234.5 | -12,34,567.891 | 26% | €1,234.50 | 12_लाख | 20 लाख",
            "۱٬۲۳۴٫۵ | ‎−۱٬۲۳۴٬۵۶۷٫۸۹۱ | ۲۶٪ | ‎€۱٬۲۳۴٫۵۰ | ۱٫۲_میلیون | ۲ میلیون",
            "١٬٢٣٤٫٥ | ؜-١٬٢٣٤٬٥٦٧٫٨٩١ | ٢٦٪؜ | ‏١٬٢٣٤٫٥٠_€ | ١٫٢_مليون | ٢ مليون",
            "1_234,5 | −1_234_567,891 | 26_% | 1_234,50_€ | 1,2_mn | 2 miljoner",
            "25.000_₫ | -5,00_US$ | -₫5 | ($5.00) | CHF-5.00 | €_-5,00 | ￥5,000 | -KWD_5.000 | -CA$5.00 | -$5.00",
            "-$5.00 | -USD_5.00 | 1.00 US dollars | 3,00 euro | 2_Mio._€ | 2345_€ | +5,00_$US",
            "1.5 km | 90 Kilometer pro Stunde | 2 dni | 5 dni | 時速 5 キロメートル | 1GB | 3 grams per liter | 5_% | -3°C",
            "999 | 1K | 1.1K | 100K | 999K | 1M | 123M | 2500T | -1.5K | 0.012 | 0",
            "1.23M | 1M",
            "1.0M",
            "1 mil | 15 mil | 1 millón | 2 mil millones | 1.2万 | 1.2億 | 1京",
            "1.001 | 1.002 | 0.3 | 1,000,000,000,000,000,000,000 | 123,456,789,012,345,680,000 | 123,456,789,012,345,678,901.25 | 1,000 | 16 | -0 | NaN | -∞",
            "1.01 | 2.68 | 1.05 | -0",
            "2 | 3 | -1 | 2 | -1 | 2",
            "1 | 2 | -2 | 1 | -2 | 2",
            "2 | 3 | -2 | 2 | -2 | 2",
            "1 | 2 | -1 | 1 | -1 | 2",
            "2 | 3 | -1 | 1 | -2 | 2",
            "1 | 2 | -2 | 1 | -2 | 2",
            "2 | 3 | -2 | 1 | -2 | 2",
            "1 | 2 | -1 | 1 | -2 | 2",
            "2 | 2 | -2 | 1 | -2 | 2",
            "1.00 | 1.05 | 1.05 | 1.05 | 0.00",
            "$5 | $5.50",
            "1.23 | 1,234.6",
            "1.2 | 1,230",
            "1234567",
            "1234 | 12,345",
            "1.234 | 1234",
            "00,012",
            "+5 | 0 | -5",
            "0 | -5",
            "5",
            "mille | 1,5 millier | 2 mille | 1,23,45,678 | €12,345,678.00 | 1,234,567,800% | 2E-1 bita",
            "๑,๒๓๔.๕ | ؜-١٬٢٣٤٫٥ | 五",
            "3–5 | ~3 | $3 – $5 | 3,00–5,00_€ | 3–5 km | 3～5",
        ]
    );
}

#[test]
fn numbers_have_parts_and_wishes() {
    let out = shown(
        r#"
        const parts = (name, options, number) => show(new Intl.NumberFormat(name, options).formatToParts(number).map(({ type, value }) => `${type}=${value}`).join(';'));
        parts('de', { style: 'currency', currency: 'EUR' }, -1234.5); parts('en', { notation: 'compact', compactDisplay: 'long' }, 1234567); parts('fr', { style: 'unit', unit: 'kilometer', unitDisplay: 'long' }, 2); parts('ar-EG', { style: 'percent' }, -0.5); parts('en', { style: 'unit', unit: 'percent' }, 5); parts('en', {}, NaN);
        const wishes = (options, name = 'en') => { const made = new Intl.NumberFormat(name, options).resolvedOptions(); show(Object.keys(made).sort().map((key) => `${key}=${made[key]}`).join(' ')); };
        wishes(); wishes({ style: 'currency', currency: 'jpy' }, 'vi'); wishes({ notation: 'compact' }); wishes({ style: 'percent', minimumFractionDigits: 1, useGrouping: false }); wishes({ maximumSignificantDigits: 4, useGrouping: true }); wishes({ minimumFractionDigits: 5 }, 'fa-IR-u-nu-latn');
        for (const options of [{ style: 'currency' }, { style: 'unit' }, { style: 'much' }, { style: 'currency', currency: 'EURO' }, { style: 'unit', unit: 'parsec' }, { maximumFractionDigits: 101 }, { minimumFractionDigits: 3, maximumFractionDigits: 2 }, { roundingMode: 'up' }]) { try { new Intl.NumberFormat('en', options); show('fine'); } catch (error) { show(error.name); } }
        show(Intl.NumberFormat.supportedLocalesOf(['vi', 'xx', 'de-AT', 'zh-Hant-TW']), (12n ** 20n).toLocaleString('de'), (5n).toLocaleString('en', { style: 'percent' }), Intl.NumberFormat('vi').format(1.5), [1.5, 2.5].map(new Intl.NumberFormat('vi').format));
    "#,
    );
    assert_eq!(
        out,
        [
            "minusSign=-;integer=1;group=.;integer=234;decimal=,;fraction=50;literal=_;currency=€",
            "integer=1;decimal=.;fraction=2;literal= ;compact=million",
            "integer=2;literal=_;unit=kilomètres",
            "literal=؜;minusSign=-;integer=٥٠;percentSign=٪;literal=؜",
            "integer=5;unit=%",
            "nan=NaN",
            "locale=en maximumFractionDigits=3 minimumFractionDigits=0 minimumIntegerDigits=1 notation=standard numberingSystem=latn roundingIncrement=1 roundingMode=halfExpand roundingPriority=auto signDisplay=auto style=decimal trailingZeroDisplay=auto useGrouping=auto",
            "currency=JPY currencyDisplay=symbol currencySign=standard locale=vi maximumFractionDigits=0 minimumFractionDigits=0 minimumIntegerDigits=1 notation=standard numberingSystem=latn roundingIncrement=1 roundingMode=halfExpand roundingPriority=auto signDisplay=auto style=currency trailingZeroDisplay=auto useGrouping=auto",
            "compactDisplay=short locale=en maximumFractionDigits=0 maximumSignificantDigits=2 minimumFractionDigits=0 minimumIntegerDigits=1 minimumSignificantDigits=1 notation=compact numberingSystem=latn roundingIncrement=1 roundingMode=halfExpand roundingPriority=morePrecision signDisplay=auto style=decimal trailingZeroDisplay=auto useGrouping=min2",
            "locale=en maximumFractionDigits=1 minimumFractionDigits=1 minimumIntegerDigits=1 notation=standard numberingSystem=latn roundingIncrement=1 roundingMode=halfExpand roundingPriority=auto signDisplay=auto style=percent trailingZeroDisplay=auto useGrouping=false",
            "locale=en maximumSignificantDigits=4 minimumIntegerDigits=1 minimumSignificantDigits=1 notation=standard numberingSystem=latn roundingIncrement=1 roundingMode=halfExpand roundingPriority=auto signDisplay=auto style=decimal trailingZeroDisplay=auto useGrouping=always",
            "locale=fa-IR-u-nu-latn maximumFractionDigits=5 minimumFractionDigits=5 minimumIntegerDigits=1 notation=standard numberingSystem=latn roundingIncrement=1 roundingMode=halfExpand roundingPriority=auto signDisplay=auto style=decimal trailingZeroDisplay=auto useGrouping=auto",
            "TypeError",
            "TypeError",
            "RangeError",
            "RangeError",
            "RangeError",
            "RangeError",
            "RangeError",
            "RangeError",
            "vi,de-AT,zh-Hant-TW | 3.833.759.992.447.475.122.176 | 500% | 1,5 | 1,5,2,5",
        ]
    );
}

#[test]
fn texts_with_numbers_follow_the_language() {
    let out = shown(
        r#"
        const kinds = (name, options, ...numbers) => { const rules = new Intl.PluralRules(name, options); show(`${name}: ${numbers.map((number) => rules.select(number)).join(' ')} of ${rules.resolvedOptions().pluralCategories.join(' ')}`); };
        kinds('vi', {}, 0, 1, 2); kinds('fr', {}, 0, 1.5, 2, 1e6); kinds('pl', {}, 1, 2, 5, 12, 22, 1.5); kinds('ar', {}, 0, 1, 2, 3, 11, 100); kinds('pt', {}, 0); kinds('pt-PT', {}, 0); kinds('ru', {}, 21, 1e20, -1); kinds('lv', {}, 0, 21, 0.1); kinds('sv', { type: 'ordinal' }, 1, 3); kinds('no', {}, 1);
        const range = (name, ...ends) => new Intl.PluralRules(name).selectRange(...ends); show(range('fr', 0, 1), range('de', 0, 1), range('ro', 1, 2), range('vi', 1, 2));
        const ago = (name, value, unit, options) => new Intl.RelativeTimeFormat(name, options).format(value, unit), auto = { numeric: 'auto' };
        show(ago('vi', -3, 'hour'), ago('vi', -1, 'day', auto), ago('de', 1, 'day'), ago('de', -2, 'day', auto), ago('pl', -2, 'months'), ago('pl', 5, 'month'), ago('fr', -1, 'year', { style: 'short' }), ago('en', -1, 'quarter', { style: 'narrow' }), ago('en', 0, 'second', auto), ago('en', -0, 'day'), ago('de', 1234.5, 'day'), ago('ar-EG', 2, 'day'));
        show(new Intl.RelativeTimeFormat('de').formatToParts(-12.5, 'minute').map(({ type, value, unit }) => `${type}=${value} ${unit}`).join(';'));
        for (const make of [() => ago('en', Infinity, 'day'), () => ago('en', 1, 'eon'), () => new Intl.ListFormat('en').format([1])]) { try { show(make()); } catch (error) { show(error.name); } }
        const list = (name, options, ...items) => new Intl.ListFormat(name, options).format(items); show(list('vi', {}, 'a', 'b', 'c'), list('de', { type: 'disjunction' }, 'a', 'b', 'c'), list('ja', {}, 'a', 'b'), list('en', { style: 'narrow', type: 'unit' }, '1 h', '5 m'), list('es', {}, 'x', 'isla'), list('es', {}, 'x', 'hielo'), list('es', { type: 'disjunction' }, 'a', 'x', 'oro'), list('en-GB', {}, 'a', 'b', 'c'), list('en', {}, 'a', 'b'), list('en', {}, 'a', 'b', 'c', 'd'), list('en', {}, 'a'), list('en', {}));
        for (const tag of ['en-US', 'de', 'vi-VN', 'ar-EG', 'en-VN', 'pt-BR']) { const { firstDay, weekend } = new Intl.Locale(tag).getWeekInfo(); show(tag, firstDay, weekend); }
        const { language, script, region, numberingSystem, calendar, numeric, baseName } = new Intl.Locale('ZH-hant-tw-u-nu-hanidec-ca-roc-kn'); show(language, script, region, numberingSystem, calendar, numeric, baseName, new Intl.Locale('fa', { calendar: 'gregory' }), new Intl.Locale('es-419').region);
    "#,
    );
    assert_eq!(
        out,
        [
            "vi: other other other of other",
            "fr: one one other many of one many other",
            "pl: one few many many few other of one few many other",
            "ar: zero one two few many other of zero one two few many other",
            "pt: one of one many other",
            "pt-PT: other of one many other",
            "ru: one many one of one few many other",
            "lv: zero one one of zero one other",
            "sv: one other of one other",
            "no: one of one other",
            "one | one | few | other",
            "3 giờ trước | Hôm qua | in 1 Tag | vorgestern | 2 miesiące temu | za 5 miesięcy | il y a 1 a | 1q ago | now | 0 days ago | in 1.234,5 Tagen | خلال يومين",
            "literal=vor  undefined;integer=12 minute;decimal=, minute;fraction=5 minute;literal= Minuten undefined",
            "RangeError",
            "RangeError",
            "TypeError",
            "a, b và c | a, b oder c | a、b | 1 h 5 m | x e isla | x y hielo | a, x u oro | a, b and c | a and b | a, b, c, and d | a | ",
            "en-US | 7 | 6,7",
            "de | 1 | 6,7",
            "vi-VN | 1 | 6,7",
            "ar-EG | 6 | 5,6",
            "en-VN | 1 | 6,7",
            "pt-BR | 7 | 6,7",
            "zh | Hant | TW | hanidec | roc | true | zh-Hant-TW | fa-u-ca-gregory | 419",
        ]
    );
}

/// Broken data would only show when a page uses that language.
#[test]
fn all_languages_can_be_used() {
    let names = languages::names().join(" ");
    let out = js(&format!(
        r#"
        const names = '{names}'.split(' '), day = new Date(2026, 4, 6), bad = [];
        for (const name of names) {{
            const texts = [day.toLocaleString(name, {{ dateStyle: 'full', timeStyle: 'full' }}), day.toLocaleDateString(name), day.toLocaleDateString(name, {{ month: 'long', weekday: 'short' }}), (-1234.5).toLocaleString(name), (5).toLocaleString(name, {{ style: 'currency', currency: 'USD' }}), (2e6).toLocaleString(name, {{ notation: 'compact' }}),
                (5).toLocaleString(name, {{ style: 'unit', unit: 'mile', unitDisplay: 'long' }}), new Intl.RelativeTimeFormat(name).format(2, 'day'), new Intl.ListFormat(name).format(['a', 'b', 'c'])];
            if (texts.some((text) => !text || /undefined|null|NaN|[{{}}|@]/.test(text))) bad.push(name, ...texts);
        }}
        console.log(names.length > 300, bad.join('\n'));
    "#
    ));
    assert_eq!(out, "true ");
}
