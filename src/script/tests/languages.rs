//! Tests of dates, numbers, sorting and names in many languages. What is expected here is what Node says. Spaces that keep
//! a number together are shown as `_`.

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

#[test]
fn texts_are_sorted_like_in_many_languages() {
    let out = shown(
        r#"
        const sorted = (language, words, options) => show(language + ': ' + words.split(' ').sort(new Intl.Collator(language, options).compare).join(' '));
        sorted('vi', 'đá da dá dà dạ dã dả đa ăn ân an e ê ơn ôn on ưu u'); sorted('en', 'đá da dá dà ăn ân an zebra Zebra apple Äpfel');
        for (const name of ['sv', 'de', 'de-u-co-phonebk', 'da', 'et']) sorted(name, 'Ärger zebra Österreich Ofen Oehler Apfel Aerobic Åre Aarhus vak wak');
        sorted('es', 'nube ñu nota oso llama luz'); sorted('es-u-co-trad', 'llama luz lomo chico cura'); sorted('cs', 'čaj cukr chata hora citron dům'); sorted('tr', 'ılık ilk Işık İzmir jant çay cam');
        sorted('zh', '东京 北京 上海 李 王 张'); sorted('zh-u-co-stroke', '东京 北京 上海 李 王 张'); sorted('zh-TW', '張 王 李 一'); sorted('ja', 'は ば ぱ ハ キョウ きょう'); sorted('ru', 'ёлка елка еж щука Ёж'); sorted('no', 'å ø æ z a'); sorted('xx', 'ä a z b');
        sorted('en', 'file10 file9 File9 file-9 file 10 2 1', { numeric: true }); sorted('en-u-kn-kf-upper', 'a10 a2 A2 A10'); sorted('en', 'co-op coop CO-OP co', { ignorePunctuation: true }); sorted('da', 'a A b B'); sorted('da', 'a A b B', { caseFirst: 'lower' }); sorted('th', 'ก-ค กข ก ข'); sorted('th', 'ก-ค กข ก ข', { ignorePunctuation: false }); sorted('de', 'Ärger Apfel Aerobic', { collation: 'phonebk' });
        show(...[['a', 'á'], ['a', 'A'], ['a', 'b'], ['a', 'a'], ['e\u0301', 'é'], ['\ud83d', '\ud83d'], ['', 'a']].map(([a, b]) => ['base', 'accent', 'case', 'variant'].map((sensitivity) => a.localeCompare(b, 'fr', { sensitivity })).join('')));
        show('đ'.localeCompare('e', 'vi'), 'đ'.localeCompare('d', 'vi'), 'z'.localeCompare('ä', 'sv'), 'z'.localeCompare('ä', ['de', 'sv']), 'z'.localeCompare('ä'), 'a10'.localeCompare('a9', undefined, { numeric: true }), 'a10'.localeCompare('a9', undefined, { numeric: false }), 'a1'.localeCompare(1), ['b', 'a', 'C'].sort(Intl.Collator().compare).join(''));
        show(...['vi', 'pl', 'sv', 'de', 'fr', 'ar'].map((name) => { const { compare } = new Intl.Collator(name, { usage: 'search', sensitivity: 'base' }); return name + [['đ', 'd'], ['ł', 'L'], ['ö', 'o'], ['ö', 'oe'], ['é', 'e'], ['أ', 'ا'], ['a', 'b']].map((pair) => (compare(...pair) === 0 ? 'y' : 'n')).join(''); }));
        for (const [name, options] of [['sv'], ['th'], ['da'], ['zh'], ['zh-TW', { sensitivity: 'base', caseFirst: 'upper' }], ['de-u-co-phonebk-kn'], ['de-u-co-phonebk', { usage: 'search' }], ['de', { collation: 'trad' }], ['en-u-kn', { numeric: false, ignorePunctuation: true }]]) show(Object.values(new Intl.Collator(name, options).resolvedOptions()).join());
        for (const options of [{ sensitivity: 'x' }, { usage: 'x' }, { caseFirst: 'x' }, { collation: '!' }]) try { 'a'.localeCompare('b', 'en', options); show('fine'); } catch (e) { show(e.name); }
    "#,
    );
    assert_eq!(
        out,
        [
            "vi: an ăn ân da dà dả dã dá dạ đa đá e ê on ôn ơn u ưu",
            "en: an ăn ân Äpfel apple da dá dà đá zebra Zebra",
            "sv: Aarhus Aerobic Apfel Oehler Ofen vak wak zebra Åre Ärger Österreich",
            "de: Aarhus Aerobic Apfel Åre Ärger Oehler Ofen Österreich vak wak zebra",
            "de-u-co-phonebk: Aarhus Ärger Aerobic Apfel Åre Oehler Österreich Ofen vak wak zebra",
            "da: Aerobic Apfel Oehler Ofen vak wak zebra Ärger Österreich Åre Aarhus",
            "et: Aarhus Aerobic Apfel Åre Oehler Ofen zebra vak wak Ärger Österreich",
            "es: llama luz nota nube ñu oso",
            "es-u-co-trad: cura chico lomo luz llama",
            "cs: citron cukr čaj dům hora chata",
            "tr: cam çay ılık Işık ilk İzmir jant",
            "zh: 北京 东京 李 上海 王 张",
            "zh-u-co-stroke: 上海 王 东京 北京 张 李",
            "zh-TW: 一 王 李 張",
            "ja: キョウ きょう は ハ ば ぱ",
            "ru: еж Ёж елка ёлка щука",
            "no: a z æ ø å",
            "xx: a ä b z",
            "en: 1 2 10 file file-9 file9 File9 file10",
            "en-u-kn-kf-upper: A2 a2 A10 a10",
            "en: co co-op coop CO-OP",
            "da: A a B b",
            "da: a A b B",
            "th: ก กข ก-ค ข",
            "th: ก ก-ค กข ข",
            "de: Ärger Aerobic Apfel",
            "0-10-1 | 00-1-1 | -1-1-1-1 | 0000 | 0000 | 0000 | -1-1-1-1",
            "-1 | 1 | -1 | 1 | 1 | 1 | -1 | 1 | abC",
            "viyyynyyn | plyyynyyn | svyynnyyn | deyynyyyn | fryyynyyn | aryyynyyn",
            "sv,sort,variant,false,default,false,false",
            "th,sort,variant,true,default,false,false",
            "da,sort,variant,false,default,false,upper",
            "zh,sort,variant,false,pinyin,false,false",
            "zh-TW,sort,base,false,stroke,false,upper",
            "de-u-co-phonebk-kn,sort,variant,false,phonebk,true,false",
            "de-u-co-phonebk,search,variant,false,default,false,false",
            "de,sort,variant,false,default,false,false",
            "en,sort,variant,true,default,false,false",
            "RangeError",
            "RangeError",
            "RangeError",
            "RangeError",
        ]
    );
}

#[test]
fn countries_and_languages_have_names() {
    let out = shown(
        r#"
        const names = (name, options, ...codes) => { const { of } = Intl.DisplayNames.prototype, list = new Intl.DisplayNames(name, options); show(name + ': ' + codes.map((code) => { try { return of.call(list, code); } catch (e) { return e.name; } }).join('; ')); };
        for (const name of ['en', 'vi', 'vi-VN', 'de', 'fr', 'ja', 'ar', 'ru', 'zh-TW', 'zh', 'es-MX', 'pt-PT', 'no', 'xx']) { names(name, { type: 'region' }, 'US', 'VN', 'DE', 'GB', '419', 'EU'); names(name, { type: 'language' }, 'en', 'vi', 'en-GB', 'pt-BR', 'de-IT', 'zh-Hant', 'sr-Latn-RS', 'yue'); }
        names('en', { type: 'region', style: 'short' }, 'US', 'GB', 'HK', 'DE'); names('en', { type: 'language', style: 'short' }, 'en-GB', 'en-US', 'az', 'fr-GB'); names('fr', { type: 'language', style: 'narrow' }, 'en-GB', 'en-US', 'fr-CA');
        names('en', { type: 'language', languageDisplay: 'standard' }, 'en-GB', 'zh-Hans', 'zh-Hant-TW', 'my-MM', 'iw', 'nb-no'); names('de', { type: 'language', languageDisplay: 'standard' }, 'zh-Hans', 'en-US', 'uz-Cyrl');
        names('en', { type: 'language' }, 'no', 'zh-Hant-TW', 'zh-Hans-CN', 'sh', 'pt-BR', 'english'); for (const name of ['zh-Hant', 'zh-Hant-HK', 'zh-Hans-CN', 'sr-Latn', 'sr']) names(name, { type: 'region' }, 'CI', 'BA');
        names('en', { type: 'region' }, 'XX', 'DD', 'USA', '', '1'); names('en', { type: 'region', fallback: 'none' }, 'XX', 'US'); names('en', { type: 'language' }, 'xx', 'xx-FR', 'en-XX', 'EN-gb', 'en_US', 'e', 'en-'); names('en', { type: 'language', fallback: 'none' }, 'xx', 'xx-FR', 'en-XX', 'en-FR');
        names('vi', { type: 'currency' }, 'VND', 'USD', 'XYZ', 'US'); names('en', { type: 'script' }, 'Latn', 'Cyrl', 'Hans', 'Xxxx', 'La'); names('de', { type: 'calendar' }, 'gregory', 'buddhist'); names('vi', { type: 'dateTimeField' }, 'day', 'month', 'Day'); names('en', { type: 'dateTimeField', style: 'short' }, 'month', 'minute');
        for (const [name, options] of [['de-AT', { type: 'language' }], ['vi', { type: 'region', style: 'short', fallback: 'none' }]]) show(JSON.stringify(new Intl.DisplayNames(name, options).resolvedOptions()));
        for (const options of [undefined, {}, { type: 'x' }, { type: 'region', style: 'x' }]) try { new Intl.DisplayNames('en', options); show('fine'); } catch (e) { show(e.name); }
        show(...['calendar', 'currency', 'unit', 'timeZone', 'collation', 'numberingSystem'].map((kind) => { const list = Intl.supportedValuesOf(kind); return list.length > 10 && list.join() === [...new Set(list)].sort().join(); }), Intl.supportedValuesOf('currency').includes('VND'), Intl.supportedValuesOf('calendar').join());
        try { Intl.supportedValuesOf('x'); } catch (e) { show(e.name); }
    "#,
    );
    assert_eq!(
        out,
        [
            "en: United States; Vietnam; Germany; United Kingdom; Latin America; European Union",
            "en: English; Vietnamese; British English; Brazilian Portuguese; German (Italy); Traditional Chinese; Serbian (Latin, Serbia); Cantonese",
            "vi: Hoa Kỳ; Việt Nam; Đức; Vương quốc Anh; Châu Mỹ La-tinh; Liên Minh Châu Âu",
            "vi: Tiếng Anh; Tiếng Việt; Tiếng Anh (Anh); Tiếng Bồ Đào Nha (Brazil); Tiếng Đức (Italy); Tiếng Trung (Phồn thể); Tiếng Serbia (Chữ La tinh, Serbia); Tiếng Quảng Đông",
            "vi-VN: Hoa Kỳ; Việt Nam; Đức; Vương quốc Anh; Châu Mỹ La-tinh; Liên Minh Châu Âu",
            "vi-VN: Tiếng Anh; Tiếng Việt; Tiếng Anh (Anh); Tiếng Bồ Đào Nha (Brazil); Tiếng Đức (Italy); Tiếng Trung (Phồn thể); Tiếng Serbia (Chữ La tinh, Serbia); Tiếng Quảng Đông",
            "de: Vereinigte Staaten; Vietnam; Deutschland; Vereinigtes Königreich; Lateinamerika; Europäische Union",
            "de: Englisch; Vietnamesisch; Englisch (Vereinigtes Königreich); Portugiesisch (Brasilien); Deutsch (Italien); Chinesisch (traditionell); Serbisch (Lateinisch, Serbien); Kantonesisch",
            "fr: États-Unis; Viêt Nam; Allemagne; Royaume-Uni; Amérique latine; Union européenne",
            "fr: anglais; vietnamien; anglais britannique; portugais brésilien; allemand (Italie); chinois traditionnel; serbe (latin, Serbie); cantonais",
            "ja: アメリカ合衆国; ベトナム; ドイツ; イギリス; ラテンアメリカ; 欧州連合",
            "ja: 英語; ベトナム語; イギリス英語; ポルトガル語 (ブラジル); ドイツ語 (イタリア); 繁体中国語; セルビア語 (ラテン文字、セルビア); 広東語",
            "ar: الولايات المتحدة; فيتنام; ألمانيا; المملكة المتحدة; أمريكا اللاتينية; الاتحاد الأوروبي",
            "ar: الإنجليزية; الفيتنامية; الإنجليزية (المملكة المتحدة); البرتغالية البرازيلية; الألمانية (إيطاليا); الصينية التقليدية; الصربية (اللاتينية، صربيا); الكَنْتُونية",
            "ru: Соединенные Штаты; Вьетнам; Германия; Великобритания; Латинская Америка; Европейский союз",
            "ru: английский; вьетнамский; британский английский; бразильский португальский; немецкий (Италия); китайский, традиционное письмо; сербский (латиница, Сербия); кантонский",
            "zh-TW: 美國; 越南; 德國; 英國; 拉丁美洲; 歐盟",
            "zh-TW: 英文; 越南文; 英文（英國）; 葡萄牙文（巴西）; 德文（義大利）; 繁體中文; 塞爾維亞文（拉丁字母，塞爾維亞）; 粵語",
            "zh: 美国; 越南; 德国; 英国; 拉丁美洲; 欧盟",
            "zh: 英语; 越南语; 英国英语; 巴西葡萄牙语; 德语（意大利）; 繁体中文; 塞尔维亚语（拉丁文，塞尔维亚）; 粤语",
            "es-MX: Estados Unidos; Vietnam; Alemania; Reino Unido; Latinoamérica; Unión Europea",
            "es-MX: inglés; vietnamita; inglés británico; portugués de Brasil; alemán (Italia); chino tradicional; serbio (latín, Serbia); cantonés",
            "pt-PT: Estados Unidos; Vietname; Alemanha; Reino Unido; América Latina; União Europeia",
            "pt-PT: inglês; vietnamita; inglês britânico; português do Brasil; alemão (Itália); chinês tradicional; sérvio (latim, Sérvia); cantonês",
            "no: USA; Vietnam; Tyskland; Storbritannia; Latin-Amerika; Den europeiske union",
            "no: engelsk; vietnamesisk; engelsk (Storbritannia); portugisisk (Brasil); tysk (Italia); tradisjonell kinesisk; serbisk (latinsk, Serbia); kantonesisk",
            "xx: United States; Vietnam; Germany; United Kingdom; Latin America; European Union",
            "xx: English; Vietnamese; British English; Brazilian Portuguese; German (Italy); Traditional Chinese; Serbian (Latin, Serbia); Cantonese",
            "en: US; UK; Hong Kong; Germany",
            "en: UK English; US English; Azeri; French (UK)",
            "fr: anglais britannique; anglais américain; français canadien",
            "en: English (United Kingdom); Chinese (Simplified); Chinese (Traditional, Taiwan); Burmese (Myanmar [Burma]); Hebrew; Norwegian Bokmål (Norway)",
            "de: Chinesisch (Vereinfacht); Englisch (Vereinigte Staaten); Usbekisch (Kyrillisch)",
            "en: Norwegian; Chinese (Traditional, Taiwan); Chinese (Simplified, China); Serbian (Latin); Brazilian Portuguese; english",
            "zh-Hant: 象牙海岸; 波士尼亞與赫塞哥維納",
            "zh-Hant-HK: 科特迪瓦; 波斯尼亞和黑塞哥維那",
            "zh-Hans-CN: 科特迪瓦; 波斯尼亚和黑塞哥维那",
            "sr-Latn: Obala Slonovače (Kot d’Ivoar); Bosna i Hercegovina",
            "sr: Обала Слоноваче (Кот д’Ивоар); Босна и Херцеговина",
            "en: XX; Germany; RangeError; RangeError; RangeError",
            "en: ; United States",
            "en: xx; xx (France); English (XX); British English; RangeError; RangeError; RangeError",
            "en: ; ; ; English (France)",
            "vi: Đồng Việt Nam; Đô la Mỹ; XYZ; RangeError",
            "en: Latin; Cyrillic; Simplified; Xxxx; RangeError",
            "de: Gregorianischer Kalender; Buddhistischer Kalender",
            "vi: Ngày; Tháng; RangeError",
            "en: mo.; min.",
            "{\"locale\":\"de-AT\",\"style\":\"long\",\"type\":\"language\",\"fallback\":\"code\",\"languageDisplay\":\"dialect\"}",
            "{\"locale\":\"vi\",\"style\":\"short\",\"type\":\"region\",\"fallback\":\"none\"}",
            "TypeError",
            "TypeError",
            "RangeError",
            "RangeError",
            "true | true | true | true | true | true | true | buddhist,chinese,coptic,dangi,ethioaa,ethiopic,gregory,hebrew,indian,islamic,islamic-civil,islamic-rgsa,islamic-tbla,islamic-umalqura,iso8601,japanese,persian,roc",
            "RangeError",
        ]
    );
}

#[test]
fn names_are_found_by_codes_in_small_letters() {
    // Unlike here, Node only gives the code back.
    let out = shown(
        "const name = (type, code) => new Intl.DisplayNames('de', { type }).of(code);
        show(name('region', 'us'), name('script', 'latn'), name('currency', 'eur'), name('language', 'EN'), name('region', 'xx'));",
    );
    assert_eq!(
        out,
        ["Vereinigte Staaten | Lateinisch | Euro | Englisch | XX"]
    );
}
