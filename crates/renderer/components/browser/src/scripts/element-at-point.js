    function isOurs(el) {
      return !!el && !!el.hasAttribute
        && (el.hasAttribute('data-kangentic-inspector') || el.hasAttribute('data-kangentic-annotations'));
    }
    function elementAtPoint(x, y) {
      var stack = document.elementsFromPoint(x, y);
      for (var index = 0; index < stack.length; index += 1) {
        var candidate = stack[index];
        if (isOurs(candidate)) continue;
        if (candidate === document.documentElement) return null;
        return candidate;
      }
      return null;
    }
