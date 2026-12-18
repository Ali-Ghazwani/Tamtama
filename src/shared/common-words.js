/**
 * Common words that are never learned as a correction or proposed as a
 * vocabulary term on their own: changing one of these everywhere would break
 * more takes than it fixes (feature B, #16).
 *
 * This file holds only the two lists. Rust reads it at build time
 * (`learn.rs`), so both sides use one list. Spelling here is plain: both
 * sides fold diacritics, tatweel, the alef forms, ى/ي and ة/ه, and case.
 */

export const COMMON_ARABIC = [
  'في', 'من', 'على', 'الى', 'إلى', 'عن', 'مع', 'هذا', 'هذه', 'ذلك', 'تلك', 'هو', 'هي', 'هم', 'هن',
  'انا', 'نحن', 'انت', 'انتم', 'انتي', 'كان', 'كانت', 'كنت', 'يكون', 'تكون', 'ليس', 'لا', 'لم', 'لن',
  'ما', 'ماذا', 'متى', 'اين', 'وين', 'كيف', 'لماذا', 'ليش', 'هل', 'نعم', 'قد', 'كل', 'بعض', 'اي',
  'التي', 'الذي', 'الذين', 'اللي', 'ثم', 'او', 'ام', 'بل', 'لكن', 'بس', 'حتى', 'اذا', 'لو', 'ان',
  'انه', 'انها', 'عند', 'عندي', 'عندك', 'عنده', 'عندنا', 'بين', 'بعد', 'قبل', 'فوق', 'تحت', 'هنا',
  'هناك', 'الان', 'اليوم', 'امس', 'بكرة', 'غدا', 'جدا', 'كثير', 'قليل', 'شيء', 'شي', 'يعني', 'طيب',
  'خلاص', 'كمان', 'برضو', 'مش', 'مو', 'لسه', 'زي', 'مثل', 'غير', 'ايضا', 'كذلك', 'فقط', 'فيه',
  'فيها', 'منه', 'منها', 'عليه', 'عليها', 'عليكم', 'له', 'لها', 'لي', 'لك', 'لنا', 'معي', 'معك',
  'اريد', 'ابغى', 'ابي', 'بدي', 'عايز', 'يمكن', 'ممكن', 'لازم', 'يجب', 'واحد', 'اثنين', 'ثلاثة',
  'سنة', 'يوم', 'وقت', 'مرة', 'الله', 'والله', 'شكرا', 'مرحبا', 'السلام', 'اهلا', 'الحمد', 'هلا',
  'كذا', 'هكذا', 'لان', 'لأن', 'عشان', 'علشان', 'حق', 'حال', 'اول', 'آخر', 'اخر', 'نفس', 'كلها',
  'كله', 'احنا', 'هاد', 'هذي', 'دا', 'دي', 'ده', 'اللهم', 'ايش', 'شو', 'وش', 'ليه', 'امتى', 'فين',
];

export const COMMON_ENGLISH = [
  'the', 'a', 'an', 'and', 'or', 'but', 'if', 'of', 'to', 'in', 'on', 'at', 'for', 'with', 'from',
  'by', 'about', 'as', 'is', 'are', 'was', 'were', 'be', 'been', 'being', 'have', 'has', 'had',
  'do', 'does', 'did', 'will', 'would', 'can', 'could', 'should', 'may', 'might', 'must', 'i',
  'you', 'he', 'she', 'it', 'we', 'they', 'me', 'him', 'her', 'us', 'them', 'my', 'your', 'his',
  'its', 'our', 'their', 'this', 'that', 'these', 'those', 'there', 'their', 'here', 'what',
  'which', 'who', 'when', 'where', 'why', 'how', 'not', 'no', 'yes', 'so', 'than', 'then', 'too',
  'very', 'just', 'also', 'only', 'all', 'any', 'some', 'each', 'every', 'more', 'most', 'other',
  'such', 'same', 'few', 'many', 'much', 'one', 'two', 'three', 'new', 'old', 'good', 'get', 'got',
  'go', 'going', 'make', 'made', 'say', 'said', 'see', 'know', 'think', 'want', 'like', 'use',
  'time', 'way', 'day', 'thing', 'now', 'well', 'back', 'even', 'still', 'into', 'over', 'after',
  'before', 'up', 'down', 'out', 'off', 'again', 'because', 'while', 'okay', 'ok', 'yeah', 'hello',
  'hi', 'thanks', 'please', 'let', 'im', "i'm", "don't", "can't", "it's", 'dont', 'cant', 'its',
];
