import math
import unittest

from main import Stroke


class StrokeTests(unittest.TestCase):
    def test_motion_contact_and_release(self):
        state = Stroke()
        model = dict(params={}, expressions=["Brows up"],
                     head=dict(joint=[200, 200], crown=[200, 100], height=100))
        for i in range(60):
            self.assertIsNone(state.update(model, [i, 350], 1/60))
        for i in range(60):
            pointer = [200 + 35 * math.sin(i * 0.25), 130]
            pose = state.update(model, pointer, 1/60)
        self.assertGreater(pose["expressions"]["Brows up"], 0.5)
        self.assertGreater(pose["camera"]["head"][0], 8)
        for _ in range(240):
            pose = state.update(model, pointer, 1/60)
        self.assertEqual(set(pose), {"cursor"})

    def test_still_cursor_and_moving_avatar(self):
        state = Stroke()
        for i in range(100):
            x = 200 + 30 * math.sin(i * 0.25)
            model = dict(params={}, expressions=[],
                         head=dict(joint=[x, 200], crown=[x, 100], height=100))
            self.assertEqual(set(state.update(model, [200, 130], 1/60)), {"cursor"})

    def test_sustained_motion_and_release(self):
        state = Stroke()
        model = dict(params={}, expressions=["happy", "blink"],
                     head=dict(joint=[200, 200], crown=[200, 100], height=100))
        for i in range(90):
            pose = state.update(model, [200 + 34 * math.sin(i * 0.18), 130], 1/60)
        self.assertGreaterEqual(len(pose["overlay"]), 4)
        self.assertEqual(len(pose["aim"]), 6)
        self.assertGreater(pose["expressions"]["blink"], 0.8)
        self.assertIn("overlay", state.update(model, None, 1/60))
        for _ in range(240):
            pose = state.update(model, None, 1/60)
        self.assertIsNone(pose)


if __name__ == "__main__":
    unittest.main()
