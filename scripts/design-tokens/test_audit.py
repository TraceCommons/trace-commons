"""What the design value check catches, and what it leaves alone."""
import unittest

import audit


def rules(line, kind=audit.SWIFT):
    return [rule for _, rule, _ in audit.strays(line, kind)]


class AuditTests(unittest.TestCase):
    def test_raw_values_are_caught(self):
        for line, rule in [
            ('.font(.system(size: 13))', 'font'),
            ('.font(.headline)', 'font'),
            ('Color(red: 1, green: 0, blue: 0)', 'color'),
            ('.foregroundStyle(.white)', 'color'),
            ('RoundedRectangle(cornerRadius: 6)', 'radius'),
            ('VStack(spacing: 7) {', 'space'),
            ('.padding(.horizontal, 18)', 'space'),
            ('.padding([.top, .leading], 5)', 'space'),
            ('.padding(-7)', 'space'),
            ('.easeOut(duration: 0.25)', 'motion'),
        ]:
            with self.subTest(line=line):
                self.assertEqual(rules(line), [rule])

    def test_tokens_and_zero_pass(self):
        for line in [
            '.glassType(GlassTokens.TypeScale.body)',
            'VStack(spacing: 0) {',
            'VStack(spacing: GlassTokens.Space.s2) {',
            '.padding(.top, GlassTokens.Space.s4)',
            '.padding()',
            'RoundedRectangle(cornerRadius: GlassTokens.Radius.tile)',
            '.foregroundStyle(GlassColor.textPrimary)',
            '.background(.clear)',
            '// was .padding(18)',
        ]:
            with self.subTest(line=line):
                self.assertEqual(rules(line), [])

    def test_a_note_excuses_its_line_and_the_next_only(self):
        self.assertEqual(rules('.padding(3) // design-ok: a point on the drawing'), [])
        text = '// design-ok: a point on the drawing\n.padding(3)\n.padding(3)'
        self.assertEqual([n for n, _, _ in audit.strays(text, audit.SWIFT)], [3])

    def test_windows_and_linux(self):
        self.assertEqual(rules('<TextBlock FontSize="12" />', audit.XAML), ['font'])
        self.assertEqual(rules('<TextBlock FontSize="{StaticResource TcBodyFontSize}" />', audit.XAML), [])
        self.assertEqual(rules('  color: #ff0000;', audit.CSS), ['color'])
        self.assertEqual(rules('  color: @tc_ink;', audit.CSS), [])

    def test_only_more_than_the_baseline_fails(self):
        self.assertEqual(audit.compare({'a': {'space': 2}}, {'a': {'space': 2}}), [])
        self.assertEqual(audit.compare({'a': {'space': 3}}, {'a': {'space': 2}}), [('a', 'space', 3, 2)])
        self.assertEqual(audit.compare({'new': {'font': 1}}, {}), [('new', 'font', 1, 0)])

    def test_update_only_lowers(self):
        self.assertEqual(
            audit.lowered({'a': {'space': 5}, 'b': {'font': 1}}, {'a': {'space': 3}, 'b': {'font': 4}, 'gone': {'color': 1}}),
            {'a': {'space': 3}, 'b': {'font': 1}})


if __name__ == '__main__':
    unittest.main()
