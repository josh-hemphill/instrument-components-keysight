// Synthetic provider deadline evidence; no platform timer precision or hardware claim.
internal sealed class ControlledDeadline
{
    private readonly object _sync = new();
    private readonly TaskCompletionSource _entered = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private readonly TaskCompletionSource _expired = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private bool _pending;
    private int _expiries;
    private string _context = "unstarted";
    private readonly System.Diagnostics.Stopwatch _elapsed = System.Diagnostics.Stopwatch.StartNew();

    public Task StartController(string context)
    {
        _context = context;
        return Task.Run(async () =>
        {
            try { await _entered.Task.WaitAsync(TimeSpan.FromSeconds(10)).ConfigureAwait(false); }
            catch (TimeoutException error) { throw Failure("enter", error); }
            lock (_sync)
            {
                if (!_pending || _expired.Task.IsCompleted || _expiries != 0)
                    throw new InvalidOperationException("Provider was not pending before independent expiry: " + context);
                _expiries++;
                _expired.SetResult();
            }
        });
    }

    private void Enter()
    {
        lock (_sync)
        {
            if (_pending || _expiries != 0) throw new InvalidOperationException("Repeated pending provider access");
            _pending = true;
            _entered.SetResult();
        }
    }

    public void Wait()
    {
        Enter();
        try { _expired.Task.WaitAsync(TimeSpan.FromSeconds(10)).GetAwaiter().GetResult(); }
        catch (TimeoutException error) { throw Failure("pending", error); }
        finally { lock (_sync) _pending = false; }
    }

    public async Task WaitAsync(CancellationToken callerCancellation)
    {
        Enter();
        try { await _expired.Task.WaitAsync(TimeSpan.FromSeconds(10), callerCancellation).ConfigureAwait(false); }
        catch (TimeoutException error) { throw Failure("pending", error); }
        finally { lock (_sync) _pending = false; }
    }

    private InvalidOperationException Failure(string phase, Exception error) => new($"Test liveness failure: {_context} phase={phase} elapsed={_elapsed.Elapsed}", error);

    public async Task Finish(Task controller, Func<int> active, Func<Task> close, Exception? primary)
    {
        var failures = new List<Exception>();
        try { await Join(controller).ConfigureAwait(false); } catch (Exception error) { failures.Add(error); }
        if (active() != 0) failures.Add(new InvalidOperationException("Provider still active before close: " + _context));
        else { try { await close().ConfigureAwait(false); } catch (Exception error) { failures.Add(error); } }
        if (failures.Count != 0)
        {
            if (primary is not null) failures.Insert(0, primary);
            throw new AggregateException("Deadline fixture cleanup failed: " + _context, failures);
        }
    }

    public async Task Join(Task controller)
    {
        // The controller itself has a bounded wait. Join its actual completion,
        // including a fault, before any provider ownership is released.
        await controller.ConfigureAwait(false);
        lock (_sync)
            if (_pending || _expiries != 1 || !_expired.Task.IsCompletedSuccessfully)
                throw new InvalidOperationException("Independent provider expiry or drain evidence is incomplete");
    }
}
